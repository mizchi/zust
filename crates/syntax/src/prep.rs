//! Preprocessing (expanding thread_local!, expanding macros, flattening `mod`, moving nested items, rewriting constructors), done incrementally
//! by remembering it per chunk across edits (on LSP didChange, the parts that did not change are not rebuilt).
//!
//! - Chunk: a range of lines cut at item boundaries (inside `mod` / `impl` / `trait` too). A boundary is after `}` / `;` / an opening `{`,
//!   before a token that begins a line (with only whitespace before it).
//! - Every preprocessing step rewrites token by token using what is collected from the whole file (macro definitions, element counts of tuple structs and variants, the module tree and `use`s,
//!   names of nested items), and does not change the number of lines (moved items are appended at the end).
//!   What is collected depends only on item declarations, so the same things are collected from a "skeleton" with the expressions inside fn bodies blanked out (nested items, `use`s,
//!   `macro_rules!`, calls of user macros that may make an item, and brackets and `;` are kept; the number of lines is the same), and the fn signatures too (`fn name() {`:
//!   no name, module, macro or arity is collected from one).
//! - If the whole skeleton is the same as last time, unchanged chunks use the previous results, and only the changed chunks are preprocessed in a source where the rest is turned into
//!   skeleton, and cut out by lines. If the skeleton changed (a declaration changed), the whole is preprocessed again.
//! - `ZUSTC_PREP_VERIFY=1` compares with a full preprocessing every time. `ZUSTC_NO_PREP_INC=1` does not use the incremental path.

use crate::fxhash::FxMap;
use crate::lexer::{self, STD_RENAMES};
use crate::macro_spans::MacroSpans;

pub type R<T> = Result<T, String>;

/// The result of preprocessing
pub struct Prep {
    pub text: String,
    /// When nested items were moved to the end: (start line in the input (0-based), number of newlines) of each moved item
    pub moved: Option<Vec<(usize, usize)>>,
    pub(crate) expanded_lint_source: Option<String>,
    pub(crate) module_scope_source: Option<Box<ModuleScopeSource>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModuleScopeSource {
    pub source: String,
    pub(crate) offsets: crate::macro_spans::ScopeOffsets,
}

impl ModuleScopeSource {
    pub fn original_offset(&self, offset: usize) -> usize {
        self.offsets.original(offset)
    }
}

impl Prep {
    fn keeps_scope_source(&self) -> bool {
        self.expanded_lint_source.is_some() || self.module_scope_source.is_some()
    }
}

fn count_nl(b: &[u8]) -> usize {
    crate::lexer::count_newlines(b)
}

fn fnv(h: u64, b: &[u8]) -> u64 {
    let mut h = h;
    for &c in b {
        h = (h ^ c as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

const FNV0: u64 = 0xcbf2_9ce4_8422_2325;

fn mix(h: u64, x: u64) -> u64 {
    let h = (h ^ x).wrapping_mul(0x0100_0000_01b3);
    h ^ (h >> 29)
}

/// Whether src writes `mod r#..`: by its `#`s (a byte search; the text with the prelude is large, and most `#`s are
/// attributes')
fn has_raw_mod(src: &str) -> bool {
    let b = src.as_bytes();
    let mut i = 0;
    while let Some(k) = src[i..].find('#') {
        let at = i + k;
        // (a raw name, `r#ref`, in a source with a `mod`: whatever is between them (whitespace, a block or line
        // comment), the tokens decide, rename_raw_mods; few sources have a raw name at all)
        if at >= 1 && b[at - 1] == b'r' && (at < 2 || !(b[at - 2].is_ascii_alphanumeric() || b[at - 2] == b'_')) && b.get(at + 1).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_') && src.contains("mod") {
            return true;
        }
        i = at + 1;
    }
    false
}

/// Expansion can put a module or import on the invocation's line after the written source was scanned.
fn expands_module_scope(written: &str, expanded: &str) -> bool {
    // Most expansions leave the surrounding modules and imports byte-for-byte intact.
    // Skip their complete lines, keeping the line pairing when the changed region adds lines.
    let matching_head = written.as_bytes().as_chunks::<64>().0.iter()
        .zip(expanded.as_bytes().as_chunks::<64>().0)
        .take_while(|(before, after)| before == after).count() * 64;
    let start = memchr::memrchr(b'\n', &written.as_bytes()[..matching_head]).map_or(0, |at| at + 1);
    let (mut written, mut expanded) = (&written[start..], &expanded[start..]);
    let matching_tail = written.as_bytes().as_rchunks::<64>().1.iter().rev()
        .zip(expanded.as_bytes().as_rchunks::<64>().1.iter().rev())
        .take_while(|(before, after)| before == after).count() * 64;
    if let Some(line_end) = memchr::memchr(b'\n', &expanded.as_bytes()[expanded.len() - matching_tail..]) {
        let written_end = written.len() - matching_tail + line_end + 1;
        let expanded_end = expanded.len() - matching_tail + line_end + 1;
        if memchr::memchr_iter(b'\n', &written.as_bytes()[..written_end]).count()
            == memchr::memchr_iter(b'\n', &expanded.as_bytes()[..expanded_end]).count()
        {
            written = &written[..written_end];
            expanded = &expanded[..expanded_end];
        }
    }
    let scope_keyword = |line: &str| {
        if line.contains("super") && line.contains("pub") { return true; }
        [b"mod", b"use"].iter().any(|word| {
            let b = line.as_bytes();
            memchr::memmem::find_iter(b, *word).any(|at| {
                (at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_'))
                    && b.get(at + word.len()).is_some_and(u8::is_ascii_whitespace)
            })
        })
    };
    written.lines().chain(std::iter::repeat("")).zip(expanded.lines())
        .any(|(before, after)| before != after && scope_keyword(after))
}

/// A flattened module can share a line with its items and its siblings.
fn has_compact_modules(src: &str) -> bool {
    memchr::memmem::find_iter(src.as_bytes(), b"mod").any(|at| {
        let rest = &src[at + 3..];
        if !rest.starts_with(char::is_whitespace)
            || at > 0 && src.as_bytes()[at - 1].is_ascii_alphanumeric()
        {
            return false;
        }
        let rest = crate::cfg::trim_trivia(rest);
        let name_end = rest.find(|c: char| !c.is_alphanumeric() && c != '_' && c != '#').unwrap_or(rest.len());
        name_end != 0 && crate::cfg::trim_trivia(&rest[name_end..]).strip_prefix('{')
            .is_some_and(|body| !body.split('\n').next().unwrap_or("").trim().is_empty())
    })
}

/// Preprocesses the whole (in with_prelude_in's original order)
pub fn prep_full(src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>) -> R<Prep> {
    prep_full_with_spans(src, crates, fix, cfg, None, None, false)
}

/// input_expanded: the source is a workspace crate's expansion with its dependencies' expanded interfaces
/// (PrepMemo::expanded), whose macros expand_for_prep finds nothing left of: it is not run (with
/// ZUSTC_PREP_EXPAND_VERIFY it is, and must leave the text as it is)
pub(crate) fn prep_full_with_spans(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, spans: Option<&mut MacroSpans>,
    module_scope_lines: Option<usize>, input_expanded: bool,
) -> R<Prep> {
    prep_full_staged(src, crates, fix, cfg, spans, module_scope_lines, input_expanded, None)
}

/// prep_full_with_spans: the passes to the modules' flattening (prep_to_flattened), then the others
/// (prep_after_flattening). With `mids`, what the first made of the input before the flattening and after it, when
/// the others read nothing of it but its text, spans and column shifts (Flattened::only_text): the record of a
/// workspace crate's preparation keeps them, for the next build to verify its prediction in stages beside each other
/// (prep_spec)
#[allow(clippy::too_many_arguments)]
pub(crate) fn prep_full_staged(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, mut spans: Option<&mut MacroSpans>,
    module_scope_lines: Option<usize>, input_expanded: bool, mids: Option<&mut crate::prep_spec::Mids>,
) -> R<Prep> {
    // (ZUSTC_PREP_PROF: each pass's time)
    let mut lap = PassLaps::new("prep_full");
    let from = fix.len();
    let a = prep_to_flatten(src, crates, fix, cfg, spans.as_deref_mut(), module_scope_lines, input_expanded, &mut lap)?;
    let before = mids.is_some().then(|| a.mid(src, &fix[from..], spans.as_deref())).flatten();
    let a = a.flatten(src, crates, fix, spans.as_deref_mut(), &mut lap);
    if let Some(mids) = mids {
        *mids = crate::prep_spec::Mids { before, flattened: a.mid(src, &fix[from..], spans.as_deref()) };
    }
    Ok(a.finish(src, crates, fix, spans, &mut lap))
}

/// What prep_full's passes to the modules' flattening made (prep_to_flattened), with what the later passes read of it
pub(crate) struct Flattened {
    /// The text of the last of them that rewrote it after the macros' expansion (None: the expansion's, else that of
    /// thread_local!'s, else the input as it was given)
    rewritten: Option<String>,
    thread_local: Option<String>,
    expanded: Option<String>,
    scope_source: Option<String>,
    /// (spans of its own for the module scopes' offsets, when it was given none)
    local_spans: Option<MacroSpans>,
}

impl Flattened {
    fn text_in<'a>(rewritten: &'a Option<String>, expanded: &'a Option<String>, thread_local: &'a Option<String>, src: &'a str) -> &'a str {
        rewritten.as_deref().or(expanded.as_deref()).or(thread_local.as_deref()).unwrap_or(src)
    }

    /// Its text (src: the input it was made of)
    pub(crate) fn text<'a>(&'a self, src: &'a str) -> &'a str {
        Flattened::text_in(&self.rewritten, &self.expanded, &self.thread_local, src)
    }

    /// Whether the later passes read nothing of it but its text (and the spans and the column shifts beside it): no
    /// expansion (its crate attributes), no module scopes' source
    pub(crate) fn only_text(&self) -> bool {
        self.expanded.is_none() && self.scope_source.is_none() && self.local_spans.is_none()
    }

    /// Its text with the column shifts and the spans after it, when the later passes read nothing else (only_text)
    pub(crate) fn mid(&self, src: &str, fix: &[(u32, u32, i32)], spans: Option<&MacroSpans>) -> Option<crate::prep_spec::Mid> {
        self.only_text().then(|| crate::prep_spec::Mid { text: self.text(src).to_owned(), fix: fix.to_vec(), spans: spans.cloned() })
    }

    /// What the passes before the modules' flattening made (prep_to_flatten), flattened (flatten_core): what
    /// prep_to_flattened makes (src: the input they were made of, spans those they were made with)
    pub(crate) fn flatten(mut self, src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, spans: Option<&mut MacroSpans>, lap: &mut PassLaps) -> Flattened {
        let spans = spans.or(self.local_spans.as_mut());
        let flat = flatten_core(Flattened::text_in(&self.rewritten, &self.expanded, &self.thread_local, src), crates, fix, spans, lap);
        if flat.is_some() {
            self.rewritten = flat;
        }
        self
    }

    /// A text the passes to the modules' flattening made, when the later passes read nothing else of it (only_text)
    pub(crate) fn of_text(text: String) -> Flattened {
        Flattened { rewritten: Some(text), thread_local: None, expanded: None, scope_source: None, local_spans: None }
    }

    /// prep_full's passes after the modules' flattening on it: prep_full's result (src: the input it was made of,
    /// spans those it was made with)
    pub(crate) fn finish(mut self, src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, spans: Option<&mut MacroSpans>, lap: &mut PassLaps) -> Prep {
        let s3 = Flattened::text_in(&self.rewritten, &self.expanded, &self.thread_local, src);
        let mut spans = spans.or(self.local_spans.as_mut());
        let (text, moved) = prep_after_flattening(s3, crates, fix, spans.as_deref_mut(), lap);
        let expanded_lint_source = self.expanded.filter(|source| crate::cfg::has_outer_crate_attr(source));
        let module_scope_source = self.scope_source.map(|source| {
            let offsets = spans.and_then(|spans| spans.scope_offsets.take()).unwrap_or_default();
            Box::new(ModuleScopeSource { source, offsets })
        });
        Prep { text, moved, expanded_lint_source, module_scope_source }
    }
}

/// prep_full's passes before the modules' flattening (Flattened::flatten): the text they made is that of the
/// Flattened (Flattened::text), which the flattening goes on from
#[allow(clippy::too_many_arguments)]
pub(crate) fn prep_to_flatten(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, mut spans: Option<&mut MacroSpans>,
    module_scope_lines: Option<usize>, input_expanded: bool, lap: &mut PassLaps,
) -> R<Flattened> {
    let tl = lexer::expand_thread_local_with_spans(src, spans.as_deref_mut());
    lap.lap("thread_local");
    let s1: &str = match &tl {
        Some(t) => t.as_str(),
        None => src,
    };
    let (expanded, may_have_std_aliases) = if !input_expanded {
        crate::macros::expand_for_prep_with_spans(s1, cfg, spans.as_deref_mut())?
    } else if std::env::var_os("ZUSTC_PREP_EXPAND_VERIFY").is_none() {
        // (nothing expanded; alias lowering checks for itself whether the text may name one)
        (None, true)
    } else {
        let before = spans.as_deref().map(|s| s.to_text());
        let (out, aliases) = crate::macros::expand_for_prep_with_spans(s1, cfg, spans.as_deref_mut())?;
        if out.as_deref().is_some_and(|t| t != s1) || spans.as_deref().map(|s| s.to_text()) != before {
            return Err("internal: the macros of an expanded source expanded again".into());
        }
        (out, aliases)
    };
    lap.lap("expand");
    let s2: &str = match &expanded {
        Some(t) => t.as_str(),
        None => s1,
    };
    let scope_end = |text: &str| match module_scope_lines {
        Some(0) => 0,
        Some(lines) => memchr::memchr_iter(b'\n', text.as_bytes()).nth(lines - 1).unwrap_or(text.len()),
        None => text.len(),
    };
    let own = &s2[..scope_end(s2)];
    let scope_source = (has_compact_modules(own)
        || expanded.is_some() && expands_module_scope(&s1[..scope_end(s1)], own))
        .then(|| s2.to_owned());
    let mut local_spans = (scope_source.is_some() && spans.is_none()).then(|| MacroSpans::new(0));
    let mut spans = spans.or(local_spans.as_mut());
    if let Some(spans) = spans.as_deref_mut() {
        spans.scope_offsets = scope_source.as_ref().map(|_| Default::default());
    }
    let derive_aliases = crate::macros::lower_derive_aliases(s2, spans.as_deref_mut());
    let s2 = derive_aliases.as_deref().unwrap_or(s2);
    let aliases = if may_have_std_aliases { crate::macros::lower_std_macro_aliases_with_spans(s2, None, spans.as_deref_mut()) } else { None };
    let s2 = aliases.as_deref().unwrap_or(s2);
    lap.lap("scope, aliases");
    if let Some(p) = std::env::var_os("ZUSTC_DUMP_PRE") {
        let _ = std::fs::write(p, s2);
    }
    // (`mod r#ref` (zerocopy, #374): its raw name as a plain one throughout, which the modules' flattening can prefix)
    let unraw = if has_raw_mod(s2) { lexer::rename_raw_mods_with_spans(s2, spans.as_deref_mut(), cfg.is_some_and(|cfg| cfg.edition == 2015)) } else { None };
    let s2: &str = unraw.as_deref().unwrap_or(s2);
    lap.lap("raw mods");
    // (a block's glob of an enum, whose variant another enum shares: hoisting moves the `use` out of the block)
    let qualified = lexer::qualify_glob_variants_with_spans(s2, crates, fix, spans.as_deref_mut());
    let s2: &str = qualified.as_deref().unwrap_or(s2);
    lap.lap("glob variants");
    let paths = lexer::flatten_modules_paths_with_spans(s2, crates, fix, spans.as_deref_mut());
    lap.lap("module paths");
    let rewritten = paths.or(qualified).or(unraw).or(aliases).or(derive_aliases);
    Ok(Flattened { rewritten, thread_local: tl, expanded, scope_source, local_spans })
}

/// prep_to_flattened: the passes before the modules' flattening (prep_to_flatten), then it
#[allow(clippy::too_many_arguments)]
pub(crate) fn prep_to_flattened(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, mut spans: Option<&mut MacroSpans>,
    module_scope_lines: Option<usize>, input_expanded: bool, lap: &mut PassLaps,
) -> R<Flattened> {
    let a = prep_to_flatten(src, crates, fix, cfg, spans.as_deref_mut(), module_scope_lines, input_expanded, lap)?;
    Ok(a.flatten(src, crates, fix, spans, lap))
}

/// The modules' flattening of a text (lexer::flatten_modules_core_with_spans), as prep_to_flattened does it after
/// the passes before it: the text it made, if it rewrote it
pub(crate) fn flatten_core(text: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, spans: Option<&mut MacroSpans>, lap: &mut PassLaps) -> Option<String> {
    let flat = lexer::flatten_modules_core_with_spans(text, crates, fix, spans);
    lap.lap("flatten");
    flat
}

/// prep_full's passes after the modules' flattening, on its text s3: the text and the items moved
pub(crate) fn prep_after_flattening(
    s3: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, mut spans: Option<&mut MacroSpans>, lap: &mut PassLaps,
) -> (String, Option<Vec<(usize, usize)>>) {
    let mut moved = None;
    let hoisted = lexer::hoist_nested_items_parts_in(s3, crates, spans.as_deref_mut()).map(|(mut body, mut parts)| {
        let mut info: Vec<(usize, usize)> = Vec::new();
        let mut multiple_layers = false;
        let mut has_mod = false;
        let first_appended_line = count_nl(s3.as_bytes()) + 1;
        while !parts.is_empty() {
            // Probe only the extracted items. If one contains another item, resolve that next layer
            // against the whole crate so its names cannot collide with already lifted siblings.
            let nested = parts.iter().any(|(_, item)| lexer::hoist_nested_items_parts(item).is_some_and(|(_, children)| !children.is_empty()));
            let mut at = 0;
            let mut line = 0;
            let (mut piece, mut piece_line) = (0, first_appended_line);
            let before_move = spans.as_deref().cloned();
            // (the text before the items are appended: its tokens give the whole's, read again only past it)
            let blanked = body.len();
            for (pos, item) in parts {
                line += count_nl(&body.as_bytes()[at..pos]);
                at = pos;
                let source_line = if line < first_appended_line {
                    line
                } else {
                    while line > piece_line + info[piece].1 {
                        piece_line += info[piece].1 + 1;
                        piece += 1;
                    }
                    info[piece].0 + (line - piece_line)
                };
                let newlines = count_nl(item.as_bytes());
                info.push((source_line, newlines));
                // (a `mod` of its own: the keyword, not the word in a comment or a literal (lexer::has_mod_token))
                has_mod |= item.contains("mod ") && lexer::has_mod_token(&item);
                body.push('\n');
                if let (Some(spans), Some(prior)) = (spans.as_deref_mut(), &before_move) {
                    let prefix = lexer::hoist_trait_scope(&item).map_or(0, |(_, len)| len);
                    spans.copy_into_tail(body.len() + prefix, prior, pos, item.len() - prefix);
                }
                body.push_str(&item);
            }
            lexer::note_rewrite(&body.as_bytes()[..blanked], body.as_bytes(), &[(blanked, blanked, body.len() - blanked)]);
            if !nested { break; }
            let Some((next, children)) = lexer::hoist_tail_parts_in(&body, blanked, crates, spans.as_deref_mut()) else { break };
            multiple_layers |= !children.is_empty();
            body = next;
            parts = children;
        }
        if !info.is_empty() {
            let unended = body.len();
            body.push('\n');
            lexer::note_rewrite(&body.as_bytes()[..unended], body.as_bytes(), &[(unended, unended, 1)]);
            if multiple_layers {
                // The incremental path joins chunks in input order. Keep children with the
                // chunk they came from, including when several items start on the same line.
                let mut newlines = memchr::memchr_iter(b'\n', body.as_bytes());
                let sep = newlines.nth(first_appended_line - 1).unwrap();
                let mut start = sep;
                let mut pieces = Vec::with_capacity(info.len());
                for &(line, count) in &info {
                    let end = newlines.nth(count).unwrap();
                    pieces.push((line, count, start, end));
                    start = end;
                }
                pieces.sort_by_key(|&(line, _, _, _)| line);
                let mut ordered = String::with_capacity(body.len());
                ordered.push_str(&body[..sep]);
                info.clear();
                let before_sort = spans.as_deref().cloned();
                for (line, count, start, end) in pieces {
                    if let (Some(spans), Some(prior)) = (spans.as_deref_mut(), &before_sort) {
                        spans.copy_into_tail(ordered.len(), prior, start, end - start);
                    }
                    ordered.push_str(&body[start..end]);
                    info.push((line, count));
                }
                ordered.push('\n');
                lexer::note_rewrite(body.as_bytes(), ordered.as_bytes(), &[(sep, body.len(), ordered.len() - sep)]);
                body = ordered;
            }
            moved = Some(info);
        }
        if has_mod { lexer::flatten_modules_fix_with_spans(&body, crates, fix, spans.as_deref_mut()).unwrap_or(body) } else { body }
    });
    lap.lap("hoist");
    let s4: &str = match &hoisted {
        Some(t) => t.as_str(),
        None => s3,
    };
    let has_paths = s4.contains("::");
    let text = crate::ctors::rewrite_ctor_values_with_spans(s4, has_paths, spans.as_deref_mut());
    lap.lap("ctors");
    // Only shorthand projections such as I::Output need the SliceIndex bound's argument.
    let text = if has_paths {
        crate::slice_index::qualify_outputs_with_spans(text.as_deref().unwrap_or(s4), spans.as_deref_mut()).or(text)
    } else {
        text
    }.unwrap_or_else(|| s4.to_owned());
    lap.lap("slice index");
    (text, moved)
}

/// (ZUSTC_PREP_PROF) The time of each of prep_full's passes, on stderr
pub(crate) struct PassLaps(Option<(u64, String)>, &'static str);

impl PassLaps {
    /// (name: what the times are printed as)
    pub(crate) fn new(name: &'static str) -> Self {
        PassLaps(std::env::var_os("ZUSTC_PREP_PROF").map(|_| (now_ns(), String::new())), name)
    }
    fn lap(&mut self, name: &str) {
        if let Some((t, out)) = &mut self.0 {
            let now = now_ns();
            out.push_str(&format!(" {name} {:.1}", (now - *t) as f64 / 1e6));
            *t = now;
        }
    }
}

impl Drop for PassLaps {
    fn drop(&mut self) {
        if let Some((_, out)) = &self.0 {
            eprintln!("{} (ms):{out}", self.1);
        }
    }
}

fn now_ns() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

/// The start of a source file without a byte order mark and a shebang line (`#!/usr/bin/env ..`, blanked to keep the
/// line numbers; `#![attr]` is not one). None when there is neither
fn file_start(src: &str) -> Option<String> {
    let bom = src.starts_with('\u{feff}');
    let s = if bom { &src[3..] } else { src };
    if !s.starts_with("#!") {
        return bom.then(|| s.to_string());
    }
    // (`#!` then whitespace / comments then `[` is an inner attribute; a doc comment, `///` / `//!` / `/**` / `/*!`,
    // is a token, as rustc's lexer reads it: `#!///bin/bash` is a shebang)
    let r = s[2..].as_bytes();
    let mut i = 0;
    loop {
        while i < r.len() && r[i].is_ascii_whitespace() {
            i += 1;
        }
        let doc = |at: &[u8]| {
            (at.starts_with(b"///") && !at.starts_with(b"////")) || at.starts_with(b"//!")
                || (at.starts_with(b"/**") && !at.starts_with(b"/***") && !at.starts_with(b"/**/")) || at.starts_with(b"/*!")
        };
        if doc(&r[i..]) {
            break;
        }
        if r[i..].starts_with(b"//") {
            while i < r.len() && r[i] != b'\n' {
                i += 1;
            }
        } else if r[i..].starts_with(b"/*") {
            match s[2 + i + 2..].find("*/") {
                Some(e) => i += 2 + e + 2,
                None => break,
            }
        } else {
            break;
        }
    }
    if r.get(i) == Some(&b'[') {
        return bom.then(|| s.to_string());
    }
    let nl = s.find('\n').unwrap_or(s.len());
    let mut out = String::with_capacity(s.len());
    out.push_str(&" ".repeat(nl));
    out.push_str(&s[nl..]);
    Some(out)
}

/// The result of a chunk: lines of the body (with newlines), items moved to the end (line within the chunk, text), column shifts (lines are counted from the start of the chunk,
/// 0-based)
struct ChunkOut {
    text: String,
    pieces: Vec<(usize, String)>,
    fix: Vec<(u32, u32, i32)>,
    /// What the macro spans of the chunk's input become (made with spans: a prepared interface's chunks): the body's,
    /// then each piece's with the newline before it
    spans: Option<ChunkSpans>,
}

/// A chunk's output spans as any source that holds the chunk takes them (ChunkOut::spans)
#[derive(Clone, Debug, Default, PartialEq)]
struct ChunkSpans {
    body: RelFrag,
    pieces: Vec<RelFrag>,
}

/// Spans (MacroSpans::frag) told by what they are in the chunk's input: each origin as the index of where it first
/// appears there (in_pattern; ROOT: the source's root, which no input has), each location's line from the chunk's
/// first line. Another source with the chunk and its input spans of the same pattern gets the same, its own origins
/// put in (decode): preparation copies origins and carries them with its edits, the root where it writes text of its
/// own, and reads none of them
#[derive(Clone, Debug, Default, PartialEq)]
struct RelFrag {
    changes: Vec<(u32, u32)>,
    locs: Vec<(u32, i32, u32)>,
    occs: Vec<(u32, i32, u32)>,
}

const ROOT: u32 = u32::MAX;

/// The input spans of a chunk at start..end whose first line is `line1` (1-based): its origins in the order they
/// first appear, and the hash of its pattern (RelFrag): 0 for one origin and no location, which is how a source
/// without spans reads
struct InPattern {
    origins: Vec<crate::macro_spans::TokenOrigin>,
    key: u64,
}

fn in_pattern(spans: &MacroSpans, sorted: (bool, bool), text: &str, start: usize, line1: u32) -> InPattern {
    // (without the white space it ends with: the newline after a crate's text is the root's, which is another in a
    // prepared interface's source than in a dependent's, and white space is no token whose origin preparation keeps
    // apart from the text's)
    let f = spans.frag_with(start, start + text.trim_end().len().max(1).min(text.len()), sorted);
    let mut origins: Vec<crate::macro_spans::TokenOrigin> = vec![];
    let mut changes: Vec<(u32, u32)> = Vec::with_capacity(f.changes.len());
    for &(at, o) in &f.changes {
        let i = match origins.iter().position(|&x| x == o) {
            Some(i) => i,
            None => {
                origins.push(o);
                origins.len() - 1
            }
        };
        // (a change to the origin in effect says nothing: one source has it where another has not)
        if changes.last().is_some_and(|&(_, p)| p == i as u32) {
            continue;
        }
        changes.push((at, i as u32));
    }
    if changes.len() <= 1 && f.locs.is_empty() && f.occs.is_empty() {
        return InPattern { origins, key: 0 };
    }
    let rel = |l: &[(u32, u32, u32)]| l.iter().map(|&(at, line, col)| (at, line as i64 - line1 as i64, col)).collect::<Vec<_>>();
    let mut h = crate::key::KeyHasher::new();
    h.add(&changes);
    h.add(&rel(&f.locs));
    h.add(&rel(&f.occs));
    InPattern { origins, key: (h.finish() as u64) | 1 }
}

/// An output fragment told by the chunk's input (RelFrag); None if it has an origin that is neither in the input nor
/// the root
fn encode_frag(f: &crate::macro_spans::SpanFrag, origins: &[crate::macro_spans::TokenOrigin], root: crate::macro_spans::TokenOrigin, line1: u32) -> Option<RelFrag> {
    let mut changes = Vec::with_capacity(f.changes.len());
    for &(at, o) in &f.changes {
        let i = match origins.iter().position(|&x| x == o) {
            Some(i) => i as u32,
            None if o == root => ROOT,
            None => return None,
        };
        changes.push((at, i));
    }
    let rel = |l: &[(u32, u32, u32)]| l.iter().map(|&(at, line, col)| (at, (line as i64 - line1 as i64) as i32, col)).collect::<Vec<_>>();
    Some(RelFrag { changes, locs: rel(&f.locs), occs: rel(&f.occs) })
}

/// What encode_frag told, with this source's origins and lines; None if it names an origin the input has not
fn decode_frag(r: &RelFrag, origins: &[crate::macro_spans::TokenOrigin], root: crate::macro_spans::TokenOrigin, line1: u32) -> Option<crate::macro_spans::SpanFrag> {
    let mut changes = Vec::with_capacity(r.changes.len());
    for &(at, i) in &r.changes {
        changes.push((at, if i == ROOT { root } else { *origins.get(i as usize)? }));
    }
    let abs = |l: &[(u32, i32, u32)]| -> Option<Vec<(u32, u32, u32)>> {
        l.iter().map(|&(at, d, col)| Some((at, u32::try_from(line1 as i64 + d as i64).ok()?, col))).collect()
    };
    Some(crate::macro_spans::SpanFrag { changes, locs: abs(&r.locs)?, occs: abs(&r.occs)? })
}

/// A dependency crate's prepared interface: its chunks' results, by (chunk hash, hash of what encloses it), from
/// its interface preprocessed with its own dependencies only. A dependent's source takes them as they are
/// (prep_reusing): what a crate's chunk becomes does not depend on its dependent (qualify_glob_variants: the
/// variants another dependency crate's enums share are not looked at)
#[derive(Default)]
pub struct Rmeta {
    out: FxMap<(u64, u64), InterfaceChunk>,
    index: InterfaceIndex,
}

#[derive(Default)]
struct InterfaceIndex {
    lines: usize,
    hash: u64,
    // Byte positions relative to the start of this crate and the
    // enclosing module/impl hashes, before adding the span keys.
    starts: Vec<(usize, u64)>,
}

fn after_lines(src: &str, lines: usize) -> Option<usize> {
    if lines == 0 { return Some(0); }
    memchr::memchr_iter(b'\n', src.as_bytes()).nth(lines - 1).map(|i| i + 1)
}

impl InterfaceIndex {
    fn new(src: &str, from: usize, starts: &[(usize, u64)]) -> Self {
        let Some(at) = after_lines(src, from) else { return Self::default() };
        let text = &src[at..];
        let layout = &starts[starts.partition_point(|&(offset, _)| offset < at)..];
        // Only store complete, separately wrapped dependency modules.
        // A leading blank line or comment may join the preceding chunk.
        let wrapper = text.trim_start_matches([' ', '\t']);
        let starts = if text.ends_with('\n') && layout.first() == Some(&(at, FNV0))
            && (wrapper.starts_with("pub mod ") || wrapper.starts_with("mod "))
        {
            layout.iter().map(|&(offset, ctx)| (offset - at, ctx)).collect()
        } else {
            vec![]
        };
        Self { lines: count_nl(text.as_bytes()), hash: fnv(FNV0, text.as_bytes()), starts }
    }
}

/// Pruning preserves lines, so even a changed dependency can be
/// skipped over to find the next unchanged one. Check the exact text
/// before using byte offsets. Re-scan changed runs from the root and
/// fall back to the whole source if a boundary isn't between items.
fn interface_starts(src: &str, deps: &[std::sync::Arc<Rmeta>], from: usize) -> Option<Vec<(usize, u64)>> {
    let mut starts = vec![];
    let mut scan = 0;
    let mut at = after_lines(src, from)?;
    let append = |starts: &mut Vec<(usize, u64)>, lo: usize, hi: usize| -> Option<()> {
        if lo == hi { return Some(()); }
        // chunk_range always emits its starting position, even when
        // only a comment or blank lines precede the next wrapper.
        let wrapper = src[lo..hi].trim_start_matches([' ', '\t']);
        if lo != 0 && !wrapper.starts_with("pub mod ") && !wrapper.starts_with("mod ") {
            return None;
        }
        let (part, end) = chunk_range(src, lo, hi, vec![(0, FNV0)]);
        if lo == 0 && part.len() == 1 && lexer::tokenize(src[..hi].as_bytes()).is_empty() {
            return None;
        }
        if end?.as_slice() != [(0, FNV0)] { return None; }
        starts.extend(part.into_iter().map(|(i, ctx, _)| (i, ctx)));
        Some(())
    };
    for dep in deps {
        let idx = &dep.index;
        let Some(len) = after_lines(&src[at..], idx.lines) else { break };
        let end = at + len;
        let text = &src[at..end];
        if !idx.starts.is_empty() && fnv(FNV0, text.as_bytes()) == idx.hash
            && idx.starts.iter().all(|&(p, _)| p < len && text.is_char_boundary(p) && (p == 0 || text.as_bytes()[p - 1] == b'\n'))
        {
            append(&mut starts, scan, at)?;
            starts.extend(idx.starts.iter().map(|&(p, ctx)| (at + p, ctx)));
            scan = end;
        }
        at = end;
    }
    if scan == 0 { return None; }
    append(&mut starts, scan, src.len())?;
    Some(starts)
}

struct InterfaceChunk {
    out: ChunkOut,
    // The unmatched delimiters depend only on the original bytes.
    delimiters: Vec<u8>,
    skeleton: InterfaceSkeleton,
}

enum InterfaceSkeleton {
    Original,
    Reduced(String),
    // This reduction assumed there were no macro_rules definitions.
    // A consumer that defines macros can change which invocations
    // produce items, so it must compute its own reduction.
    WithoutMacros(String),
    Recompute,
}

impl InterfaceSkeleton {
    fn cached<'a>(&'a self, src: &'a str, names: &[String]) -> Option<&'a str> {
        match self {
            Self::Original => Some(src),
            Self::Reduced(sk) => Some(sk),
            Self::WithoutMacros(sk) if names.is_empty() => Some(sk),
            Self::WithoutMacros(_) | Self::Recompute => None,
        }
    }

    fn new(src: &str) -> Self {
        let (sk, _, keeps) = skeleton(src, &[], &[]);
        if keeps {
            Self::Recompute
        } else if src.contains('!') {
            // Avoid storing another copy of an unchanged chunk.
            if sk.len() < src.len() { Self::WithoutMacros(sk) } else { Self::Recompute }
        } else if sk == src {
            Self::Original
        } else {
            Self::Reduced(sk)
        }
    }
}

impl Rmeta {
    /// Number of chunks
    pub fn len(&self) -> usize {
        self.out.len()
    }

    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    /// As bytes (from_bytes reads them back), in a fixed order
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut keys: Vec<&(u64, u64)> = self.out.keys().collect();
        keys.sort_unstable();
        let mut b = Vec::new();
        let num = |b: &mut Vec<u8>, x: u64| b.extend_from_slice(&x.to_le_bytes());
        let text = |b: &mut Vec<u8>, t: &str| {
            b.extend_from_slice(&(t.len() as u64).to_le_bytes());
            b.extend_from_slice(t.as_bytes());
        };
        b.extend_from_slice(b"ZRM2");
        num(&mut b, self.index.lines as u64);
        num(&mut b, self.index.hash);
        num(&mut b, self.index.starts.len() as u64);
        for &(offset, ctx) in &self.index.starts {
            num(&mut b, offset as u64);
            num(&mut b, ctx);
        }
        num(&mut b, keys.len() as u64);
        for k in keys {
            let chunk = &self.out[k];
            let o = &chunk.out;
            num(&mut b, k.0);
            num(&mut b, k.1);
            num(&mut b, chunk.delimiters.len() as u64);
            b.extend_from_slice(&chunk.delimiters);
            match &chunk.skeleton {
                InterfaceSkeleton::Original => b.push(0),
                InterfaceSkeleton::Reduced(sk) => {
                    b.push(1);
                    text(&mut b, sk);
                }
                InterfaceSkeleton::Recompute => b.push(2),
                InterfaceSkeleton::WithoutMacros(sk) => {
                    b.push(3);
                    text(&mut b, sk);
                }
            }
            text(&mut b, &o.text);
            num(&mut b, o.pieces.len() as u64);
            for (l, t) in &o.pieces {
                num(&mut b, *l as u64);
                text(&mut b, t);
            }
            num(&mut b, o.fix.len() as u64);
            for &(l, c, d) in &o.fix {
                num(&mut b, l as u64);
                num(&mut b, c as u64);
                num(&mut b, d as i64 as u64);
            }
            match &o.spans {
                None => num(&mut b, 0),
                Some(sp) => {
                    num(&mut b, 1 + sp.pieces.len() as u64);
                    for f in std::iter::once(&sp.body).chain(&sp.pieces) {
                        num(&mut b, f.changes.len() as u64);
                        for &(at, i) in &f.changes {
                            num(&mut b, at as u64);
                            num(&mut b, i as u64);
                        }
                        for l in [&f.locs, &f.occs] {
                            num(&mut b, l.len() as u64);
                            for &(at, d, col) in l {
                                num(&mut b, at as u64);
                                num(&mut b, d as i64 as u64);
                                num(&mut b, col as u64);
                            }
                        }
                    }
                }
            }
        }
        b
    }

    /// What to_bytes wrote; None if it is not that
    pub fn from_bytes(b: &[u8]) -> Option<Rmeta> {
        let b = b.strip_prefix(b"ZRM2")?;
        let mut at = 0usize;
        let num = |at: &mut usize| -> Option<u64> {
            let x = u64::from_le_bytes(b.get(*at..at.checked_add(8)?)?.try_into().ok()?);
            *at += 8;
            Some(x)
        };
        let text = |at: &mut usize| -> Option<String> {
            let len = usize::try_from(num(at)?).ok()?;
            let t = std::str::from_utf8(b.get(*at..at.checked_add(len)?)?).ok()?.to_owned();
            *at += len;
            Some(t)
        };
        let lines = usize::try_from(num(&mut at)?).ok()?;
        let hash = num(&mut at)?;
        let mut starts = vec![];
        for _ in 0..num(&mut at)? {
            let offset = usize::try_from(num(&mut at)?).ok()?;
            let ctx = num(&mut at)?;
            if starts.last().map_or((offset, ctx) != (0, FNV0), |&(last, _)| offset <= last) {
                return None;
            }
            starts.push((offset, ctx));
        }
        let index = InterfaceIndex { lines, hash, starts };
        let mut out = FxMap::default();
        for _ in 0..num(&mut at)? {
            let k = (num(&mut at)?, num(&mut at)?);
            let n = usize::try_from(num(&mut at)?).ok()?;
            let delimiters = b.get(at..at.checked_add(n)?)?.to_vec();
            at += n;
            let tag = *b.get(at)?;
            at += 1;
            let skeleton = match tag {
                0 => InterfaceSkeleton::Original,
                1 => InterfaceSkeleton::Reduced(text(&mut at)?),
                2 => InterfaceSkeleton::Recompute,
                3 => InterfaceSkeleton::WithoutMacros(text(&mut at)?),
                _ => return None,
            };
            let t = text(&mut at)?;
            let mut pieces = vec![];
            for _ in 0..num(&mut at)? {
                pieces.push((num(&mut at)? as usize, text(&mut at)?));
            }
            let mut fix = vec![];
            for _ in 0..num(&mut at)? {
                fix.push((num(&mut at)? as u32, num(&mut at)? as u32, num(&mut at)? as i64 as i32));
            }
            let mut frags = vec![];
            for _ in 0..num(&mut at)? {
                let mut f = RelFrag::default();
                for _ in 0..num(&mut at)? {
                    f.changes.push((num(&mut at)? as u32, num(&mut at)? as u32));
                }
                for l in [&mut f.locs, &mut f.occs] {
                    for _ in 0..num(&mut at)? {
                        l.push((num(&mut at)? as u32, num(&mut at)? as i64 as i32, num(&mut at)? as u32));
                    }
                }
                frags.push(f);
            }
            let spans = (!frags.is_empty()).then(|| {
                let body = frags.remove(0);
                ChunkSpans { body, pieces: frags }
            });
            if spans.as_ref().is_some_and(|sp| sp.pieces.len() != pieces.len()) {
                return None;
            }
            let out_chunk = ChunkOut { text: t, pieces, fix, spans };
            out.insert(k, InterfaceChunk { out: out_chunk, delimiters, skeleton });
        }
        (at == b.len()).then_some(Rmeta { out, index })
    }
}

/// What a hoisted item starts with, on its first line: the line it was written on (from 1), `/*zust:line=12*/`, which
/// an error in it is reported at (a comment: no token, the item's hash stays). A line the program starts with such a
/// comment of its own is read as a mark too (the lines after it, to the next mark, as written at its line)
pub const HOIST_MARK: &str = "/*zust:line=";

fn hoist_mark_offsets(text: &str) -> impl Iterator<Item = usize> + '_ {
    // Search for one uncommon byte before checking the prefix. Most prepared
    // sources have no marks, and the single-byte search skips their bodies.
    let bytes = text.as_bytes();
    memchr::memchr_iter(b'z', bytes).filter_map(|z| {
        let start = z.checked_sub(2)?;
        bytes[start..].starts_with(HOIST_MARK.as_bytes()).then_some(start)
    })
}

#[inline]
pub fn has_hoist_mark(text: &str) -> bool {
    text.len() >= HOIST_MARK.len() && hoist_mark_offsets(text).next().is_some()
}

pub(crate) fn hoist_mark_starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    hoist_mark_offsets(text).filter(|&start| start == 0 || text.as_bytes()[start - 1] == b'\n')
}

/// The lifted pieces that carry their original trait scope, by byte range in the prepared source.
pub fn hoisted_trait_scopes(text: &str) -> Vec<(usize, usize, Vec<String>)> {
    let mut marks = hoist_mark_starts(text).peekable();
    let mut scopes = Vec::new();
    while let Some(start) = marks.next() {
        let end = marks.peek().copied().unwrap_or(text.len());
        let Some((_, piece)) = text[start..end].split_once("*/") else { continue };
        if let Some((names, _)) = lexer::hoist_trait_scope(piece) {
            scopes.push((start, end, names.split(',').map(str::to_owned).collect()));
        }
    }
    scopes
}

fn hoist_mark(line0: usize) -> String {
    format!("{HOIST_MARK}{}*/", line0 + 1)
}

/// The full preprocessing's text, each hoisted item marked with the line it was written on
pub fn marked(p: Prep) -> String {
    marked_with_spans(p, None)
}

pub(crate) fn marked_with_spans(p: Prep, spans: Option<&mut MacroSpans>) -> String {
    let Some(info) = &p.moved else { return p.text };
    let b = p.text.as_bytes();
    let total_nl = crate::newlines::count(b);
    let tail_nl: usize = info.iter().map(|&(_, nl)| nl + 1).sum::<usize>() + 1;
    // (the body has the input's lines; then `\n` and each piece, then a last `\n`)
    let Some(body_nl) = total_nl.checked_sub(tail_nl) else { return p.text };
    // (the body's last `\n`: the text's (body_nl + 1)-th)
    let sep = crate::newlines::after_nth(b, body_nl + 1).map_or(0, |e| e - 1);
    let mut out = String::with_capacity(p.text.len() + info.len() * 20);
    out.push_str(&p.text[..sep]);
    let mut at = sep;
    let mut edits = Vec::new();
    for &(line, pnl) in info {
        // (at the `\n` before the piece: the piece runs pnl lines more, to the next `\n`)
        out.push('\n');
        let mark = hoist_mark(line);
        out.push_str(&mark);
        let start = at + 1;
        if spans.is_some() {
            edits.push((start, start, mark.len()));
        }
        // (to its (pnl + 1)-th `\n` from start, or the end)
        let e = b.get(start..).and_then(|r| crate::newlines::after_nth(r, pnl + 1)).map_or(b.len().max(start), |x| start + x - 1);
        out.push_str(&p.text[start..e]);
        at = e;
    }
    out.push_str(&p.text[at..]);
    if let Some(spans) = spans {
        spans.rewrite(edits);
    }
    out
}

/// The hoisted items' marks of a preprocessed text: (its line, the line it was written on), in order. Empty without
pub fn hoist_marks(text: &str) -> Vec<(usize, usize)> {
    let mut marks = Vec::new();
    let (mut prev, mut line) = (0, 1);
    for start in hoist_mark_starts(text) {
        let marker = text[start + HOIST_MARK.len()..].split('\n').next().unwrap();
        let Some(original) = marker.split("*/").next().and_then(|n| n.parse().ok()) else { continue };
        line += count_nl(&text.as_bytes()[prev..start]);
        prev = start;
        marks.push((line, original));
    }
    marks
}

/// With hoist_marks: the line a line of a hoisted item was written on (None before every mark)
#[inline]
pub fn hoisted_at(marks: &[(usize, usize)], line: usize) -> Option<usize> {
    // (the hoisted items are a tail of a few hundred lines: most lines asked of are before every mark, told by the
    // first, with no search)
    let &(first, _) = marks.first()?;
    if line < first {
        return None;
    }
    let k = marks.partition_point(|&(at, _)| at <= line);
    let &(at, orig) = marks.get(k.checked_sub(1)?)?;
    Some(orig + (line - at))
}

/// The line an error at `line` of the preprocessed text was written on, when it is in a hoisted item (HOIST_MARK)
pub fn hoisted_line(text: &str, line: usize) -> Option<usize> {
    if !has_hoist_mark(text) {
        return None;
    }
    let mut best: Option<(usize, usize)> = None;
    let mut ln = 1;
    for (i, l) in text.split('\n').enumerate() {
        ln = i + 1;
        if ln > line {
            break;
        }
        if let Some(r) = l.strip_prefix(HOIST_MARK) {
            if let Some(n) = r.split("*/").next().and_then(|n| n.parse::<usize>().ok()) {
                best = Some((ln, n));
            }
        }
    }
    let _ = ln;
    best.map(|(at, orig)| orig + (line - at))
}

#[derive(Default)]
pub struct PrepMemo {
    /// Number of calls (the first one only preprocesses the whole: a build that preprocesses only once does not record chunks)
    calls: u32,
    /// crates and cfg
    key: u64,
    /// Hash of the whole skeleton
    fp: u64,
    /// Chunk hash → the macros defined in it
    names: FxMap<u64, Vec<MacroDef>>,
    /// Chunk hash → what is left of its delimiters once those that match are taken away (lexer::delims_left)
    delims: FxMap<u64, Option<Vec<u8>>>,
    /// (chunk hash, hash of the set of macro names) → (skeleton, its hash, whether it keeps something where the full
    /// preparation may read it otherwise (skeleton))
    skel: FxMap<(u64, u64), (String, u64, bool)>,
    /// The previous input and the chunk start positions (position, hash of what encloses it, levels)
    chunks: Option<(String, Vec<(usize, u64, Levels)>, bool)>,
    /// (chunk hash, hash of what encloses it (mod / impl / trait), index among identical ones) → result
    out: FxMap<(u64, u64, u32), ChunkOut>,
    /// Whether the last call reused chunks (the incremental path) rather than preprocessing the whole
    inc: bool,
    /// Keep the chunks from the first call on (keep_from_first)
    keep_first: bool,
    /// The expanded source before flattening, only for outer crate attributes lost in that step.
    pub expanded_lint_source: Option<String>,
    /// The source and offset map needed when module boundaries share a line.
    pub module_scope_source: Option<Box<ModuleScopeSource>>,
    /// The dependency crates' prepared interfaces, whose chunks the source's lines from rmeta_from on (0-based) take
    /// as they are (prep_reusing)
    pub rmeta: Vec<std::sync::Arc<Rmeta>>,
    pub rmeta_from: usize,
    /// The unpruned input for ZUSTC_RMETA_VERIFY, separate from the compiler input.
    pub verify_source: Option<(String, Option<MacroSpans>)>,
    verifying: bool,
    /// The source is a workspace crate's expansion with its dependencies' expanded interfaces (build_workspace's):
    /// its macros are not expanded again (prep_full_with_spans)
    pub expanded: bool,
    /// The last build's record of this crate's full preparation, which the next preparation predicts its result from
    /// (prep_spec), set by the session that keeps it
    pub spec_record: Option<crate::prep_spec::PrepRecord>,
    /// The record being read and decoded beside the analysis's start (taken instead of spec_record when that is None)
    pub spec_record_load: Option<std::thread::JoinHandle<Option<crate::prep_spec::PrepRecord>>>,
    /// Whether to keep the record of the full preparation (spec_new): the session will write it for the next build
    pub spec_keep: bool,
    /// The record to keep, of the last preparation
    pub spec_new: Option<crate::prep_spec::PrepRecord>,
    /// Where the session keeps the record (with spec_keep): the full preparation running beside the analysis writes
    /// its record there itself, on a thread of its own once it is made (spec_write), not the session after the analysis
    pub spec_record_path: Option<std::path::PathBuf>,
    /// The thread writing the record of the last full preparation beside an analysis (spec_record_path): the session
    /// waits for it before it exits
    pub spec_write: Option<std::thread::JoinHandle<()>>,
    /// The full preparation running beside an analysis of the prediction
    spec: Option<crate::prep_spec::Speculation>,
    /// The full preparation's result, for the analysis done again after a prediction it is not
    spec_real: Option<crate::prep_spec::Real>,
    /// std_renames' renames of the source the next preparation is given (std_renames_noting), for its record
    pub spec_renames: Option<Vec<(u32, u8)>>,
    /// The prediction of std_renames' result and of the preparation of it (guess_renamed), which the next preparation
    /// takes, its renames verified beside the analysis too
    spec_guess: Option<crate::prep_spec::Guess>,
    /// The raw source's tokens, when the renames verified beside the analysis read them (prep_spec::Stage0)
    pub raw_tokens: Option<std::sync::mpsc::Receiver<Option<std::sync::Arc<Vec<(u8, usize, usize)>>>>>,
}

impl PrepMemo {
    /// Whether the last call of `prep` used the incremental path with retained or prepared chunks
    pub fn was_incremental(&self) -> bool {
        self.inc
    }

    /// Keeps the chunks from the first call on, for a session whose document will be edited (zust-analyzer): its
    /// first edit can then reuse them. Otherwise the first call only preprocesses the whole, and a build that
    /// preprocesses once does not pay for keeping them (+20–40% of prep)
    pub fn keep_from_first(&mut self) {
        self.keep_first = true;
    }

    /// Forgets the chunks (not the number of calls, nor keep_from_first, nor the speculation's state)
    fn forget(&mut self) {
        let rmeta = std::mem::take(&mut self.rmeta);
        let (spec_record, spec_new, spec, spec_real) = (self.spec_record.take(), self.spec_new.take(), self.spec.take(), self.spec_real.take());
        let (spec_record_load, spec_renames, spec_guess) = (self.spec_record_load.take(), self.spec_renames.take(), self.spec_guess.take());
        let raw_tokens = self.raw_tokens.take();
        let (spec_record_path, spec_write) = (self.spec_record_path.take(), self.spec_write.take());
        *self = PrepMemo {
            calls: self.calls, keep_first: self.keep_first, rmeta, rmeta_from: self.rmeta_from, expanded: self.expanded, verifying: self.verifying,
            spec_record, spec_record_load, spec_keep: self.spec_keep, spec_new, spec, spec_real, spec_renames, spec_guess,
            raw_tokens, spec_record_path, spec_write, ..PrepMemo::default()
        };
    }

    /// Whether the full preparation running beside the analysis has found its result is not the prediction
    pub fn speculation_missed(&self) -> bool {
        self.spec.as_ref().is_some_and(crate::prep_spec::Speculation::missed)
    }

    /// Waits for the full preparation that runs beside the analysis: None without one, Some(true) when its result is
    /// the prediction, Some(false) when not (the next preparation then takes its result, or prepares in full). The
    /// record to keep is spec_new after it
    pub fn finish_speculation(&mut self) -> Option<bool> {
        let (same, real, record, write) = self.spec.take()?.finish();
        self.spec_new = record;
        if let Some(w) = write {
            self.spec_write = Some(w);
        }
        if !same {
            self.spec_real = real;
        }
        Some(same)
    }

    /// The number of calls, to put back for an analysis done again
    pub fn calls(&self) -> u32 {
        self.calls
    }

    pub fn set_calls(&mut self, calls: u32) {
        self.calls = calls;
    }
}

/// std_renames' result predicted from the record of the last preparation (prep_spec::predict_renamed), when the
/// preparation of src's renamed text will take its prediction (spec_prep): that prediction is made here too, and the
/// renames are verified beside the analysis with it. None where std_renames is to run (std_renames_noting): no record,
/// no prediction, or a source the preparation reads otherwise (prep_with_spans: a byte order mark, a shebang, the
/// dependencies' prepared interfaces). `ZUSTC_NO_PREP_SPEC0=1` turns it off
pub(crate) fn guess_renamed(
    src: &str, crates: &[String], cfg: Option<&crate::cfg::CfgSet>, memo: &mut PrepMemo, spans: Option<&MacroSpans>,
) -> Option<String> {
    memo.spec_guess = None;
    let spans_in = spans?;
    if !(memo.spec_keep && memo.expanded && memo.spec_real.is_none() && memo.rmeta.is_empty())
        || std::env::var_os("ZUSTC_NO_PREP_SPEC").is_some() || std::env::var_os("ZUSTC_NO_PREP_SPEC0").is_some()
        || src.starts_with('\u{feff}') || src.starts_with("#!")
    {
        return None;
    }
    if memo.spec_record.is_none() {
        memo.spec_record = memo.spec_record_load.take().and_then(|h| h.join().ok().flatten());
    }
    let rec = memo.spec_record.as_ref()?;
    let scope_lines = (memo.rmeta_from > 0).then_some(memo.rmeta_from);
    let key = crate::prep_spec::key(crates, cfg, memo.expanded, scope_lines.is_some(), true);
    let (renamed, _) = crate::prep_spec::predict_renamed(rec, src)?;
    let predicted = crate::prep_spec::predict(rec, key, &renamed, Some(spans_in))?;
    memo.spec_guess = Some(crate::prep_spec::Guess { raw: src.to_string(), predicted });
    Some(renamed)
}

/// Whether the preparation predicted is verified in stages beside each other (prep_spec::start_split): not when it
/// has the source of module scopes, nor with ZUSTC_NO_PREP_SPLIT
fn splits(predicted: &crate::prep_spec::Predicted) -> bool {
    predicted.scope.is_none() && std::env::var_os("ZUSTC_NO_PREP_SPLIT").is_none()
}

/// The preparation of a workspace crate whose session keeps its record (PrepMemo::spec_keep): the result a missed
/// prediction found, a prediction (prep_spec) with the full preparation beside it, or the full preparation, recorded
fn spec_prep(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, memo: &mut PrepMemo,
    mut spans: Option<&mut MacroSpans>, scope_lines: Option<usize>,
) -> R<String> {
    use crate::prep_spec::SplitPrediction;
    let verified = |memo: &mut PrepMemo, fix: &mut Vec<(u32, u32, i32)>, spans: Option<&mut MacroSpans>, real: crate::prep_spec::Real| {
        let (text, f, spans_out, lint, scope) = real?;
        fix.extend(f);
        if let (Some(s), Some(out)) = (spans, spans_out) {
            *s = out;
        }
        memo.expanded_lint_source = lint;
        memo.module_scope_source = scope;
        Ok(text)
    };
    if let Some(real) = memo.spec_real.take() {
        return verified(memo, fix, spans, real);
    }
    let key = crate::prep_spec::key(crates, cfg, memo.expanded, scope_lines.is_some(), spans.is_some());
    let spans_in = spans.as_deref().cloned();
    // (std_renames' result predicted (guess_renamed), and the preparation of that prediction: src is it)
    if let Some(guess) = memo.spec_guess.take() {
        let rec = memo.spec_record.take().map(std::sync::Arc::new);
        let predicted = std::sync::Arc::new(guess.predicted);
        fix.extend(predicted.fix.iter().copied());
        if let (Some(s), Some(out)) = (spans, &predicted.spans) {
            *s = out.clone();
        }
        memo.module_scope_source = predicted.scope.clone();
        let text = predicted.text.clone();
        let (tokens, rx) = std::sync::mpsc::channel();
        memo.raw_tokens = Some(rx);
        let stage0 = crate::prep_spec::Stage0 { raw: guess.raw, tokens };
        let (src, crates, cfg) = (src.to_string(), crates.to_vec(), cfg.cloned());
        memo.spec = Some(match rec.filter(|_| splits(&predicted)) {
            Some(rec) => crate::prep_spec::start_split(SplitPrediction::Final(predicted), rec, key, src, crates, cfg, spans_in, scope_lines, memo.expanded, Err(stage0), memo.spec_record_path.clone()),
            None => crate::prep_spec::start(predicted, key, src, crates, cfg, spans_in, scope_lines, memo.expanded, Err(stage0), memo.spec_record_path.clone()),
        });
        return Ok(text);
    }
    let renames = memo.spec_renames.take();
    let record = memo.spec_record.take().or_else(|| memo.spec_record_load.take().and_then(|h| h.join().ok().flatten()));
    let record = record.filter(|_| memo.expanded && std::env::var_os("ZUSTC_NO_PREP_SPEC").is_none()).map(std::sync::Arc::new);
    if let Some(rec) = &record
        && let Some(predicted) = crate::prep_spec::predict(rec, key, src, spans_in.as_ref())
    {
        // (the text after the modules' flattening predicted too, on the thread of the second stage: the full
        // preparation's two stages are verified beside each other, the second on the predicted text)
        let rec = rec.clone();
        let predicted = std::sync::Arc::new(predicted);
        fix.extend(predicted.fix.iter().copied());
        if let (Some(s), Some(out)) = (spans, &predicted.spans) {
            *s = out.clone();
        }
        memo.module_scope_source = predicted.scope.clone();
        let text = predicted.text.clone();
        let (src, crates, cfg) = (src.to_string(), crates.to_vec(), cfg.cloned());
        memo.spec = Some(if splits(&predicted) {
            crate::prep_spec::start_split(SplitPrediction::Final(predicted), rec, key, src, crates, cfg, spans_in, scope_lines, memo.expanded, Ok(renames), memo.spec_record_path.clone())
        } else {
            crate::prep_spec::start(predicted, key, src, crates, cfg, spans_in, scope_lines, memo.expanded, Ok(renames), memo.spec_record_path.clone())
        });
        return Ok(text);
    }
    // A line shift can leave the flattened input predictable even when
    // hoisting has to regenerate names. Verify it before exposing the text.
    if let Some(rec) = record
        && std::env::var_os("ZUSTC_NO_PREP_SPLIT").is_none()
        && let Some(mid) = crate::prep_spec::predict_mid(&rec, key, src, spans_in.as_ref())
    {
        memo.spec = Some(crate::prep_spec::start_split(
            SplitPrediction::Flattened(mid), rec, key, src.to_string(), crates.to_vec(),
            cfg.cloned(), spans_in.clone(), scope_lines, memo.expanded, Ok(renames.clone()), memo.spec_record_path.clone(),
        ));
        memo.finish_speculation();
        if let Some(real) = memo.spec_real.take() {
            return verified(memo, fix, spans, real);
        }
    }
    let mut f = vec![];
    let mut mids = crate::prep_spec::Mids::default();
    let mut p = prep_full_staged(src, crates, &mut f, cfg, spans.as_deref_mut(), scope_lines, memo.expanded, Some(&mut mids))?;
    memo.expanded_lint_source = p.expanded_lint_source.take();
    memo.module_scope_source = p.module_scope_source.take();
    let text = marked_with_spans(p, spans.as_deref_mut());
    if memo.expanded_lint_source.is_none()
        && crate::prep_spec::spans_recordable(spans_in.as_ref())
        && crate::prep_spec::spans_recordable(spans.as_deref())
    {
        memo.spec_new = Some(crate::prep_spec::PrepRecord {
            key, input: src.to_string(), spans_in, text: text.clone(), fix: f.clone(), spans_out: spans.as_deref().cloned(),
            scope: memo.module_scope_source.clone(),
            mid: mids.flattened.filter(|m| crate::prep_spec::spans_recordable(m.spans.as_ref())), renames,
            mid0: mids.before.filter(|m| crate::prep_spec::spans_recordable(m.spans.as_ref())),
        });
    } else if std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some() {
        eprintln!("prep: not recordable: lint source {} spans in {} out {}", memo.expanded_lint_source.is_some(),
            crate::prep_spec::spans_recordable(spans_in.as_ref()), crate::prep_spec::spans_recordable(spans.as_deref()));
    }
    fix.extend(f);
    Ok(text)
}

/// Chunk start position (byte), and the hash of what encloses it (the sequence of mod names / impl / trait)
type Levels = Vec<(i32, u64)>;

/// The chunk start positions (including from) of src[from..to] (from is a chunk boundary, levels the levels there), and the levels at the end.
/// If the end is not between items (or a comment / string may still be open), the levels at the end are None
fn chunk_range(src: &str, from: usize, to: usize, init: Levels) -> (Vec<(usize, u64, Levels)>, Option<Levels>) {
    let s = &src.as_bytes()[..to];
    let toks0 = lexer::tokenize(&s[from..]);
    let toks: Vec<(u8, usize, usize)> = toks0.iter().map(|t| (t.0, t.1 + from, t.2 + from)).collect();
    // (Levels: (depth of the braces inside, hash of what encloses))
    let mut levels: Levels = init;
    let first_ctx = levels[levels.len() - 1].1;
    let mut out: Vec<(usize, u64, Levels)> = vec![(from, first_ctx, levels.clone())];
    let mut depth = levels[levels.len() - 1].0;
    let mut pd = 0i32;
    // Whether we are between items, whether the previous token is `}` / `;` / a `{` that opens a level
    let mut at_b = true;
    let mut prev_ok = true;
    // The first word of the item (excluding pub / unsafe / async), the mod's name, whether fn was seen
    let mut head: Vec<u8> = vec![];
    let mut mod_name: Vec<u8> = vec![];
    let mut want_name = false;
    let mut saw_fn = false;
    // (Where the line of the last boundary asked about was read up to, where it starts, and whether anything but
    // white space comes in it before that: from the line of `from`, which can start before it)
    let line_start = s[..from].iter().rposition(|&c| c == b'\n').map_or(0, |p| p + 1);
    let mut line = (from, line_start, s[line_start..from].iter().any(|&c| c != b' ' && c != b'\t' && c != b'\r'));
    let mut k = 0;
    while k < toks.len() {
        let (kind, a, b) = toks[k];
        let lvl = levels[levels.len() - 1];
        if at_b && prev_ok && pd == 0 && depth == lvl.0 && k > 0 {
            // (If only whitespace lies from the line start to this token, the line start is a boundary. Read back
            // from the token to its line's start, but not past the last token asked about: what lies before it on
            // the line is known. A line of many items, as a macro's expansion makes one, is read once, not back from
            // each of them)
            let (read, mut i, mut nonblank) = (line.0, a, false);
            while i > read && s[i - 1] != b'\n' {
                if s[i - 1] != b' ' && s[i - 1] != b'\t' && s[i - 1] != b'\r' {
                    nonblank = true;
                }
                i -= 1;
            }
            line = if i > read { (a, i, nonblank) } else { (a, line.1, line.2 || nonblank) };
            let (ls, blank) = (line.1, !line.2);
            if blank && ls > out[out.len() - 1].0 {
                out.push((ls, lvl.1, levels.clone()));
            }
        }
        if kind == 1 {
            let c = s[a];
            if c == b'{' {
                let hd: &[u8] = &head;
                let opens = pd == 0 && depth == lvl.0 && (hd == b"mod" || hd == b"impl" || hd == b"trait" || (hd == b"extern" && !saw_fn));
                depth += 1;
                if opens {
                    let mut h = mix(lvl.1, head.len() as u64);
                    h = fnv(h, &head);
                    if hd == b"mod" {
                        h = fnv(mix(h, 7), &mod_name);
                    }
                    levels.push((depth, h));
                    at_b = true;
                    prev_ok = true;
                    head.clear();
                    saw_fn = false;
                } else {
                    at_b = false;
                    prev_ok = false;
                }
            } else if c == b'}' {
                depth -= 1;
                if depth < lvl.0 && levels.len() > 1 {
                    levels.pop();
                    at_b = true;
                    prev_ok = true;
                    head.clear();
                    saw_fn = false;
                } else if depth == lvl.0 && pd == 0 {
                    at_b = true;
                    prev_ok = true;
                    head.clear();
                    saw_fn = false;
                } else {
                    prev_ok = false;
                }
            } else if c == b'(' || c == b'[' {
                pd += 1;
                at_b = false;
                prev_ok = false;
            } else if c == b')' || c == b']' {
                pd -= 1;
                prev_ok = false;
            } else if c == b';' {
                if depth == lvl.0 && pd == 0 {
                    at_b = true;
                    prev_ok = true;
                    head.clear();
                    saw_fn = false;
                } else {
                    prev_ok = false;
                }
            } else {
                at_b = false;
                prev_ok = false;
            }
        } else {
            if kind == 0 {
                let w = &s[a..b];
                if want_name {
                    mod_name = w.to_vec();
                    want_name = false;
                }
                if pd == 0 && depth == lvl.0 && head.is_empty() && w != b"pub" && w != b"unsafe" && w != b"async" {
                    head = w.to_vec();
                    if w == b"mod" {
                        want_name = true;
                    }
                }
                if w == b"fn" {
                    saw_fn = true;
                }
            }
            at_b = false;
            prev_ok = false;
        }
        k += 1;
    }
    let lvl = levels[levels.len() - 1];
    let last_end = match toks.last() {
        Some(t) => t.2,
        None => from,
    };
    let mut clean = at_b && prev_ok && pd == 0 && depth == lvl.0;
    // (After the last token, only whitespace and `//` comments)
    let g = &s[last_end..];
    let mut i = 0;
    while i < g.len() && clean {
        if g[i].is_ascii_whitespace() {
            i += 1;
        } else if g[i] == b'/' && i + 1 < g.len() && g[i + 1] == b'/' {
            while i < g.len() && g[i] != b'\n' {
                i += 1;
            }
        } else {
            clean = false;
        }
    }
    (out, if clean { Some(levels) } else { None })
}

/// Chunk start positions and the hashes of what encloses them (with a previous result, only re-cuts around the changed part)
/// The second is whether the brackets of the whole balance (the incremental path is not used for unbalanced sources)
fn chunk_starts(src: &str, memo: &mut Option<(String, Vec<(usize, u64, Levels)>, bool)>) -> (Vec<(usize, u64)>, bool) {
    let r = match memo.as_ref() {
        Some((old, st, bal)) => chunk_diff(old, st, src).map(|v| (v, *bal)),
        None => None,
    };
    let (st, bal) = match r {
        Some(v) => v,
        None => {
            let (v, end) = chunk_range(src, 0, src.len(), vec![(0, FNV0)]);
            let bal = end == Some(vec![(0, FNV0)]);
            (v, bal)
        }
    };
    let out = st.iter().map(|x| (x.0, x.1)).collect();
    *memo = Some((src.to_string(), st, bal));
    (out, bal)
}

fn chunk_diff(old: &str, st: &[(usize, u64, Levels)], new: &str) -> Option<Vec<(usize, u64, Levels)>> {
    let (p, n) = (old.as_bytes(), new.as_bytes());
    if p == n {
        return Some(st.to_vec());
    }
    let lim = p.len().min(n.len());
    let mut pre = 0;
    while pre < lim && p[pre] == n[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < lim - pre && p[p.len() - 1 - suf] == n[n.len() - 1 - suf] {
        suf += 1;
    }
    // Front: the chunks whose next boundary is before the changed part
    let mut j = 0;
    while j + 1 < st.len() && st[j + 1].0 <= pre {
        j += 1;
    }
    let a = st[j].0;
    // Back: the first boundary that starts after the changed part
    let chg_end = p.len() - suf;
    let m = st.iter().position(|x| x.0 > chg_end && x.0 > a);
    let (b_old, tail) = match m {
        Some(m) => (st[m].0, m),
        None => (p.len(), st.len()),
    };
    let b_new = (b_old + n.len()).checked_sub(p.len())?;
    if b_new < a {
        return None;
    }
    let (mid, end) = chunk_range(new, a, b_new, st[j].2.clone());
    if tail < st.len() {
        // (Not used unless the end of the re-cut part is at the same levels as the start of the first chunk behind it)
        if end.as_ref() != Some(&st[tail].2) {
            return None;
        }
    }
    let mut out: Vec<(usize, u64, Levels)> = st[..j].to_vec();
    out.extend(mid);
    let d = n.len() as i64 - p.len() as i64;
    for x in &st[tail..] {
        out.push(((x.0 as i64 + d) as usize, x.1, x.2.clone()));
    }
    Some(out)
}

/// A macro a chunk defines: its name, whether its rules may make an item (they have an item's keyword), and the
/// macros they call
#[derive(Clone)]
struct MacroDef {
    name: String,
    items: bool,
    calls: Vec<String>,
}

/// The keywords an item starts with (or has: `impl`, `extern`): tokens without any of them make no item
const ITEM_WORDS: [&[u8]; 14] = [b"fn", b"struct", b"enum", b"impl", b"trait", b"mod", b"use", b"static", b"const", b"macro_rules", b"macro", b"type", b"union", b"extern"];

/// Whether the tokens a..b have an item's keyword, and the macros they call (`name!`). A call through a metavariable
/// (`$m!()`, the macro its input names) may make anything: it counts as an item's keyword
fn items_and_calls(s: &[u8], toks: &[(u8, usize, usize)], a: usize, b: usize) -> (bool, Vec<String>) {
    let mut items = false;
    let mut calls: Vec<String> = vec![];
    for m in a..b.min(toks.len()) {
        if toks[m].0 != 0 {
            continue;
        }
        let w = &s[toks[m].1..toks[m].2];
        items |= ITEM_WORDS.contains(&w);
        if m + 1 < toks.len() && toks[m + 1].0 == 1 && s[toks[m + 1].1] == b'!' {
            // (`$ m!()` too: the macro parser reads `$` and the name as two tokens, with space between them or not)
            if m > 0 && toks[m - 1].0 == 1 && s[toks[m - 1].1] == b'$' {
                items = true;
                continue;
            }
            let w = String::from_utf8_lossy(w).into_owned();
            if !calls.contains(&w) {
                calls.push(w);
            }
        }
    }
    (items, calls)
}

/// A std macro that expands to an expression (not `include!`, `thread_local!`, `cfg_select!`, which can give items)
fn std_expr_macro(n: &str) -> bool {
    lexer::is_std_macro(n) && !matches!(n, "include" | "thread_local" | "global_asm" | "cfg_select" | "cfg_match")
}

/// The macros defined in a chunk
fn macro_defs(t: &str) -> Vec<MacroDef> {
    let mut v = vec![];
    if !t.contains("macro_rules") {
        return v;
    }
    let s = t.as_bytes();
    let toks = lexer::tokenize(s);
    let n = toks.len();
    let opens = |k: usize| k < n && toks[k].0 == 1 && matches!(s[toks[k].1], b'(' | b'[' | b'{');
    let mut k = 0;
    while k + 2 < n {
        if toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == b"macro_rules" && toks[k + 1].0 == 1 && s[toks[k + 1].1] == b'!' && toks[k + 2].0 == 0 {
            let name = String::from_utf8_lossy(&s[toks[k + 2].1..toks[k + 2].2]).into_owned();
            // (its rules: the brackets after the name, to the one that closes them; none read, it may make anything)
            let (items, calls) = if opens(k + 3) {
                let mut d = 0i32;
                let mut e = k + 3;
                while e < n {
                    if toks[e].0 == 1 {
                        match s[toks[e].1] {
                            b'(' | b'[' | b'{' => d += 1,
                            b')' | b']' | b'}' => {
                                d -= 1;
                                if d == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    e += 1;
                }
                items_and_calls(s, &toks, k + 4, e)
            } else {
                (true, vec![])
            };
            v.push(MacroDef { name, items, calls });
        }
        k += 1;
    }
    v
}

/// The macros whose calls make no item: no rules of theirs have an item's keyword, and they call only such macros and
/// std's that expand to expressions (to a fixed point; for a name defined twice, all its definitions). Sorted as names
fn item_free(defs: &[MacroDef], names: &[String]) -> Vec<String> {
    // (each name's definitions: whether one has an item's keyword, and all the macros they call)
    let mut by_name: FxMap<&str, (bool, Vec<&str>)> = FxMap::default();
    for d in defs {
        let e = by_name.entry(d.name.as_str()).or_default();
        e.0 |= d.items;
        e.1.extend(d.calls.iter().map(|c| c.as_str()));
    }
    let mut free: crate::fxhash::FxSet<&str> = by_name.iter().filter(|(_, e)| !e.0).map(|(n, _)| *n).collect();
    // (a round takes away those that call a macro no longer free; until a round takes none)
    loop {
        let out: Vec<&str> = free
            .iter()
            .copied()
            .filter(|n| !by_name[n].1.iter().all(|c| free.contains(c) || (!by_name.contains_key(c) && std_expr_macro(c))))
            .collect();
        if out.is_empty() {
            break;
        }
        for n in out {
            free.remove(n);
        }
    }
    names.iter().filter(|n| free.contains(n.as_str())).cloned().collect()
}

/// Skeleton: within fn bodies, removes the tokens that are not items / calls of user macros that may make one (and thread_local!) /
/// brackets / `;` (free: the macros whose calls make no item, item_free).
/// The number of newlines stays the same (newlines inside removed tokens and whitespace are kept). With the hash of what
/// it keeps as written, and whether it keeps something out of the place it was in (odd): attributes after a token that
/// ends no statement (`fo#[cfg(any())] mod m {..}`, which the full preparation does not read as the item's, but the
/// skeleton, which blanks `fo`, would), or a `mod m { .. }` where no statement starts. A chunk of such is not reused
fn skeleton(t: &str, names: &[String], free: &[String]) -> (String, u64, bool) {
    let s = t.as_bytes();
    let toks = lexer::tokenize(s);
    let n = toks.len();
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && s[toks[k].1] == c;
    let mut blank = vec![false; n];
    // (what each token is, for the hash: 0 outside the bodies, 1 in a body (kept only if a bracket or `;`), 2 in an item
    // or macro call a body keeps)
    let mut kind = vec![0u8; n];
    let mut odd = false;
    let mut depth = 0i32;
    let mut pending_fn = false;
    let mut bodies: Vec<i32> = vec![];
    // (The last token of an item or a macro call)
    let end_of = |k: usize, mac: bool| -> usize {
        if mac {
            // (k + 2 is the opening bracket)
            let mut d = 0i32;
            let mut j = k + 2;
            while j < n {
                if toks[j].0 == 1 {
                    let c = s[toks[j].1];
                    if c == b'(' || c == b'[' || c == b'{' {
                        d += 1;
                    } else if c == b')' || c == b']' || c == b'}' {
                        d -= 1;
                        if d == 0 {
                            return j;
                        }
                    }
                }
                j += 1;
            }
            return n - 1;
        }
        let mut d = 0i32;
        let mut j = k + 1;
        while j < n {
            if toks[j].0 == 1 {
                let c = s[toks[j].1];
                if c == b'(' || c == b'[' {
                    d += 1;
                } else if c == b')' || c == b']' {
                    d -= 1;
                } else if c == b';' && d == 0 {
                    return j;
                } else if c == b'{' && d == 0 {
                    let mut e = 0i32;
                    let mut m = j;
                    while m < n {
                        if is_sym(m, b'{') {
                            e += 1;
                        } else if is_sym(m, b'}') {
                            e -= 1;
                            if e == 0 {
                                return m;
                            }
                        }
                        m += 1;
                    }
                    return n - 1;
                }
            }
            j += 1;
        }
        n - 1
    };
    // ((opening token, closing token, whether something is kept) per body, and the bodies open (indices of spans))
    let mut spans: Vec<(usize, usize, bool)> = vec![];
    let mut open_at: Vec<usize> = vec![];
    // Initializer expressions of const / static (from `=` to `;`): removed except for calls of user macros
    let mut init_start: usize = 0;
    let mut init_end: usize = 0;
    let mut k = 0;
    while k < n {
        let in_body = match bodies.last() {
            Some(&d) => depth > d,
            None => false,
        };
        let in_init = k >= init_start && k < init_end;
        // thread_local! is expanded across the entire reduced source.
        // Blanking even one initializer in a parenthesized invocation makes
        // the lexer abandon expansion of every other invocation as well.
        if !in_body && !in_init && k + 2 < n && toks[k].0 == 0
            && &s[toks[k].1..toks[k].2] == b"thread_local" && is_sym(k + 1, b'!')
            && (is_sym(k + 2, b'(') || is_sym(k + 2, b'{'))
        {
            k = end_of(k, true) + 1;
            continue;
        }
        // (a `macro_rules!` outside the bodies is kept as written, as one in a body is: a `fn f() { .. }` in its rules is
        // no body to blank, and the calls of the changed chunks expand what it says)
        if !in_body && !in_init && toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == b"macro_rules" && k + 3 < n && is_sym(k + 1, b'!') && toks[k + 2].0 == 0 {
            if toks[k + 3].0 == 1 && matches!(s[toks[k + 3].1], b'(' | b'[' | b'{') {
                let mut d = 0i32;
                let mut j = k + 3;
                while j < n {
                    if toks[j].0 == 1 {
                        match s[toks[j].1] {
                            b'(' | b'[' | b'{' => d += 1,
                            b')' | b']' | b'}' => {
                                d -= 1;
                                if d == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    j += 1;
                }
                k = j + 1;
                continue;
            }
        }
        if (in_body || in_init) && toks[k].0 == 0 {
            let w = &s[toks[k].1..toks[k].2];
            let stmt_start = k == 0 || is_sym(k - 1, b'{') || is_sym(k - 1, b'}') || is_sym(k - 1, b';') || is_sym(k - 1, b']');
            // (what hoist_parts_at takes for an item's start, `pub fn` / `unsafe fn` / `async fn` / `extern "C" {..}` too:
            // a skeleton keeps more than it moves, never less (an `unsafe {..}` block is kept whole, which is only text))
            let item_kw = in_body
                && matches!(
                    w,
                    b"fn" | b"struct"
                        | b"enum"
                        | b"const"
                        | b"use"
                        | b"static"
                        | b"impl"
                        | b"trait"
                        | b"type"
                        | b"mod"
                        | b"union"
                        | b"macro_rules"
                        | b"pub"
                        | b"unsafe"
                        | b"async"
                        | b"extern"
                        | b"safe"
                );
            // (and a `mod m { .. }` anywhere in a body, as flatten_modules finds them: where it is not a statement's
            // start too)
            let inline_mod = in_body && w == b"mod" && k + 2 < n && toks[k + 1].0 == 0 && is_sym(k + 2, b'{');
            let mac = k + 2 < n
                && is_sym(k + 1, b'!')
                && (is_sym(k + 2, b'(') || is_sym(k + 2, b'[') || is_sym(k + 2, b'{'))
                && (w == b"thread_local" || names.iter().any(|x| x.as_bytes() == w));
            // (except a call of a macro that makes no item (item_free), with no item in its input and only calls of such
            // macros: an expression, which no other chunk's output reads. Blanked as the body's other expressions are:
            // `sum_all!(a, b, c)` calling itself took a round of expansion over the whole reduced source per argument)
            let mac = mac
                && !(free.iter().any(|x| x.as_bytes() == w) && {
                    let (items, calls) = items_and_calls(s, &toks, k + 3, end_of(k, true));
                    !items && calls.iter().all(|c| free.contains(c) || (!names.contains(c) && std_expr_macro(c)))
                });
            if (stmt_start && item_kw) || inline_mod || mac {
                // (with the attributes before it, `#[cfg(..)] fn f() {}`: what they say decides what is moved)
                let mut a = k;
                while a >= 2 && is_sym(a - 1, b']') {
                    let mut d = 0i32;
                    let mut j = a - 1;
                    loop {
                        if is_sym(j, b']') {
                            d += 1;
                        } else if is_sym(j, b'[') {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                        if j == 0 {
                            break;
                        }
                        j -= 1;
                    }
                    if d != 0 || j == 0 || !is_sym(j - 1, b'#') {
                        break;
                    }
                    a = j - 1;
                }
                if a < k && a > 0 && !(is_sym(a - 1, b'{') || is_sym(a - 1, b'}') || is_sym(a - 1, b';')) {
                    odd = true;
                }
                if inline_mod && !stmt_start {
                    odd = true;
                }
                for m in a..k {
                    blank[m] = false;
                    kind[m] = 2;
                }
                // (Kept. The braces inside balance, so the depth does not change. Every body it is in keeps something:
                // not only the last one opened, which may have closed already (a `fn` type before a block,
                // `let f: fn() = || { .. };`), and not only the innermost, which an outer one would blank)
                if in_body {
                    for &o in &open_at {
                        spans[o].2 = true;
                    }
                }
                let e = end_of(k, mac && !(stmt_start && item_kw) && !inline_mod);
                for m in k..=e.min(n - 1) {
                    kind[m] = 2;
                }
                k = e + 1;
                continue;
            }
        }
        if in_init {
            blank[k] = true;
            k += 1;
            continue;
        }
        if in_body {
            kind[k] = 1;
            let keep = toks[k].0 == 1 && matches!(s[toks[k].1], b'{' | b'}' | b'(' | b')' | b'[' | b']' | b';');
            if !keep {
                blank[k] = true;
            }
        } else if toks[k].0 == 0 && depth == 0 && k >= init_end {
            // (The initializer of a const / static at the outermost level of the chunk: from after `=` to before `;`)
            let w = &s[toks[k].1..toks[k].2];
            let is_fn = k + 1 < n && toks[k + 1].0 == 0 && &s[toks[k + 1].1..toks[k + 1].2] == b"fn";
            // (not a lifetime's name, `&'static [&'static str]`, which the tokens give as the word after the `'`: the
            // `=` of a match arm after it was taken for an initializer's, and the body blanked to its end)
            let lifetime = toks[k].1 > 0 && s[toks[k].1 - 1] == b'\'';
            // (nor a raw pointer's, `fn create(ptr: *const Entry) -> Self { while let .. = .. }`, or a const generic's,
            // `<const N: usize = 2>`: the `=` after it was taken for an initializer's, and the fn's body blanked to its
            // end, its braces too (syn's buffer.rs: the dependents' reduced source did not balance, mizchi/zust#1290))
            let not_item = k > 0 && (is_sym(k - 1, b'*') || is_sym(k - 1, b'<') || is_sym(k - 1, b','));
            if (w == b"const" || w == b"static") && !is_fn && !lifetime && !not_item {
                let mut j = k + 1;
                let mut d = 0i32;
                let mut eq = n;
                while j < n {
                    if toks[j].0 == 1 {
                        let c = s[toks[j].1];
                        if c == b'(' || c == b'[' || c == b'{' {
                            d += 1;
                        } else if c == b')' || c == b']' || c == b'}' {
                            d -= 1;
                        } else if c == b';' && d <= 0 {
                            break;
                        } else if c == b'=' && d <= 0 {
                            eq = j;
                            break;
                        }
                    }
                    j += 1;
                }
                if eq < n {
                    let mut e = eq + 1;
                    let mut dd = 0i32;
                    while e < n {
                        if toks[e].0 == 1 {
                            let c = s[toks[e].1];
                            if c == b'(' || c == b'[' || c == b'{' {
                                dd += 1;
                            } else if c == b')' || c == b']' || c == b'}' {
                                dd -= 1;
                            } else if c == b';' && dd <= 0 {
                                break;
                            }
                        }
                        e += 1;
                    }
                    // (an initializer that holds an item, `const F: fn() = { fn inner() {..} inner };`, is kept as written:
                    // hoist_parts_at moves its items as a fn body's, and their names count with the others')
                    let holds_item = (eq + 1..e).any(|m| {
                        toks[m].0 == 0
                            && m > 0
                            && (is_sym(m - 1, b'{') || is_sym(m - 1, b'}') || is_sym(m - 1, b';') || is_sym(m - 1, b']'))
                            && matches!(
                                &s[toks[m].1..toks[m].2],
                                b"fn" | b"struct" | b"enum" | b"const" | b"use" | b"static" | b"impl" | b"trait" | b"type" | b"mod" | b"union" | b"macro_rules" | b"pub" | b"unsafe" | b"async" | b"extern"
                            )
                    });
                    if !holds_item {
                        init_start = eq + 1;
                        init_end = e;
                    }
                }
            }
        }
        if toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == b"fn" {
            pending_fn = true;
        }
        if toks[k].0 == 1 {
            match s[toks[k].1] {
                b'{' => {
                    if pending_fn {
                        bodies.push(depth);
                        open_at.push(spans.len());
                        spans.push((k, n, false));
                        pending_fn = false;
                    }
                    depth += 1;
                }
                b'}' => {
                    depth -= 1;
                    if bodies.last() == Some(&depth) {
                        bodies.pop();
                        if let Some(o) = open_at.pop() {
                            spans[o].1 = k;
                        }
                    }
                }
                b';' => pending_fn = false,
                _ => {}
            }
        }
        k += 1;
    }
    let sig = blank_signatures(s, &toks, &kind, &blank, &spans);
    // (For a body with nothing to keep, remove everything inside, brackets included)
    for &(o, c, has) in &spans {
        if !has && c < n {
            let mut m = o + 1;
            while m < c {
                blank[m] = true;
                m += 1;
            }
        }
    }
    let mut out: Vec<u8> = Vec::with_capacity(t.len() / 2 + 16);
    let mut last = 0usize;
    let squeeze = |out: &mut Vec<u8>, b: &[u8]| {
        let nl = count_nl(b);
        if nl == 0 {
            if !b.is_empty() && !matches!(out.last(), Some(b' ') | Some(b'\n')) {
                out.push(b' ');
            }
        } else {
            for _ in 0..nl {
                out.push(b'\n');
            }
        }
    };
    // (and its hash, of what it keeps as written, without the whitespace between what a body keeps of its own (its
    // brackets and `;`): what a body's blanking leaves (spaces, and the newlines that keep the lines) is not in it,
    // so a line added to a body changes no hash. The lines are each chunk's own: no other chunk's output moves with
    // them. The items and macro calls a body keeps, and what is outside the bodies, are hashed with their whitespace:
    // a `macro_rules!`'s is in what its uses expand to)
    // (of a body's own brackets, only those around something it keeps: a statement or a block with nothing kept in
    // it, added or removed, changes no hash either. What a body keeps moves no other chunk's output but by its names
    // and the blocks it is in, which those brackets are)
    let mut holds = vec![false; n];
    let mut open: Vec<usize> = vec![];
    for k in 0..n {
        if kind[k] == 2 {
            for &o in &open {
                holds[o] = true;
            }
        } else if !blank[k] && toks[k].0 == 1 {
            match s[toks[k].1] {
                b'{' | b'(' | b'[' => open.push(k),
                b'}' | b')' | b']' => {
                    if let Some(o) = open.pop() {
                        holds[k] = holds[o];
                    }
                }
                _ => {}
            }
        }
    }
    // (a signature's tokens (sig) are blanked in the text, and hashed as kept: a changed signature changes the hash, as
    // it did when it was kept)
    let mut h = FNV0;
    for k in 0..n {
        let (a, b) = (toks[k].1, toks[k].2);
        if a < last {
            continue;
        }
        let out_blank = blank[k] || sig[k] || (k > 0 && (blank[k - 1] || sig[k - 1]));
        if out_blank {
            squeeze(&mut out, &s[last..a]);
        } else {
            out.extend_from_slice(&s[last..a]);
        }
        if !(blank[k] || (k > 0 && blank[k - 1])) {
            let prev = if k > 0 { kind[k - 1] } else { 0 };
            if !((prev == 1 || kind[k] == 1) && prev != 2 && kind[k] != 2) {
                h = fnv(h, &s[last..a]);
            }
        }
        if blank[k] || sig[k] {
            squeeze(&mut out, &s[a..b]);
            if !matches!(out.last(), Some(b' ') | Some(b'\n')) {
                out.push(b' ');
            }
        } else {
            out.extend_from_slice(&s[a..b]);
        }
        if !blank[k] && (kind[k] != 1 || holds[k]) {
            h = fnv(mix(h, 1), &s[a..b]);
        }
        last = b;
    }
    if n > 0 && (blank[n - 1] || sig[n - 1]) {
        squeeze(&mut out, &s[last..]);
    } else {
        out.extend_from_slice(&s[last..]);
    }
    if !(n > 0 && blank[n - 1]) {
        h = fnv(h, &s[last..]);
    }
    (String::from_utf8(out).unwrap_or_else(|_| t.to_string()), h, odd)
}

/// The tokens of the skeleton's fn signatures to blank: of each `fn name<..>(..) -> .. where .. {` / `;` outside the
/// bodies, its generics, what is in its parentheses and what is after them (`fn name() {`). What the preparation
/// collects from the other chunks (names, modules, `use`s, macros, tuple arities) is in no signature, and a third of
/// a skeleton's tokens were signatures. Left as written: one in a macro call or an attribute (a macro may read it),
/// one with a `!`, `#` or brace in it (a macro call, an attribute, a struct pattern, a const block), and the
/// signature of a fn whose body keeps something (a nested item is moved out with the generics around it in view)
/// spans: the bodies, (their `{`, their `}`, whether they keep something)
fn blank_signatures(s: &[u8], toks: &[(u8, usize, usize)], kind: &[u8], blank: &[bool], spans: &[(usize, usize, bool)]) -> Vec<bool> {
    let n = toks.len();
    let mut sig = vec![false; n];
    let sym = |k: usize| -> Option<u8> { (k < n && toks[k].0 == 1).then(|| s[toks[k].1]) };
    let word = |k: usize| -> &[u8] { if k < n && toks[k].0 == 0 { &s[toks[k].1..toks[k].2] } else { b"" } };
    // (the closing bracket of the one opened at k)
    let close_of = |k: usize| -> Option<usize> {
        let mut d = 0i32;
        for j in k..n {
            match sym(j) {
                Some(b'(' | b'[' | b'{') => d += 1,
                Some(b')' | b']' | b'}') => {
                    d -= 1;
                    if d == 0 {
                        return Some(j);
                    }
                }
                _ => {}
            }
        }
        None
    };
    let keeps: crate::fxhash::FxSet<usize> = spans.iter().filter(|x| x.2).map(|x| x.0).collect();
    let mut k = 0;
    while k + 2 < n {
        if kind[k] != 0 || blank[k] {
            k += 1;
            continue;
        }
        // (a macro call (`m! { .. }`, `macro_rules! m { .. }`) or an attribute: passed over whole)
        let opens_at = |j: usize| matches!(sym(j), Some(b'(' | b'[' | b'{'));
        if toks[k].0 == 0 && sym(k + 1) == Some(b'!') && (opens_at(k + 2) || (toks[k + 2].0 == 0 && opens_at(k + 3))) {
            let o = if opens_at(k + 2) { k + 2 } else { k + 3 };
            k = close_of(o).map_or(n, |c| c + 1);
            continue;
        }
        if sym(k) == Some(b'#') && (sym(k + 1) == Some(b'[') || (sym(k + 1) == Some(b'!') && sym(k + 2) == Some(b'['))) {
            let o = if sym(k + 1) == Some(b'[') { k + 1 } else { k + 2 };
            let next = close_of(o).map_or(n, |c| c + 1);
            // Codegen hints supply no names, paths, variants or macro
            // definitions to other chunks. Keep the original hash and
            // line breaks, and leave macro input and inner attributes alone.
            if o == k + 1 && matches!(word(k + 2), b"inline" | b"cold")
                && (next == k + 4 && sym(k + 3) == Some(b']')
                    || next == k + 7 && sym(k + 3) == Some(b'(') && matches!(word(k + 4), b"always" | b"never")
                        && sym(k + 5) == Some(b')') && sym(k + 6) == Some(b']'))
            {
                sig[k..next].fill(true);
            }
            k = next;
            continue;
        }
        if word(k) != b"fn" || toks[k + 1].0 != 0 || !matches!(sym(k + 2), Some(b'<' | b'(')) {
            k += 1;
            continue;
        }
        // Generics: to the `>` that closes the first `<` (not the `>` of `->`)
        let mut j = k + 2;
        let mut ok = true;
        if sym(j) == Some(b'<') {
            let mut d = 0i32;
            loop {
                if j >= n {
                    ok = false;
                    break;
                }
                match sym(j) {
                    Some(b'<') => d += 1,
                    Some(b'>') if !(sym(j - 1) == Some(b'-') && toks[j - 1].2 == toks[j].1) => {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                    Some(b'{' | b'}' | b';' | b'!' | b'#') => {
                        ok = false;
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            j += 1;
        }
        // The parameters, then what is after them, to the body's `{` or the `;`
        let close = if ok && sym(j) == Some(b'(') { close_of(j) } else { None };
        let mut end = None;
        if let Some(c) = close {
            let mut d = 0i32;
            let mut m = c + 1;
            while m < n {
                match sym(m) {
                    Some(b'(' | b'[') => d += 1,
                    Some(b')' | b']') => d -= 1,
                    Some(b'{' | b';') if d == 0 => {
                        end = Some(m);
                        break;
                    }
                    Some(b'{' | b'}' | b'!' | b'#') => break,
                    _ => {}
                }
                m += 1;
            }
        }
        let (Some(c), Some(e)) = (close, end) else {
            k += 1;
            continue;
        };
        let inner = (k + 2..j).chain(j + 1..c).chain(c + 1..e);
        let fine = inner.clone().all(|m| kind[m] == 0 && !blank[m] && !matches!(sym(m), Some(b'{' | b'}' | b'!' | b'#')));
        if fine && !(sym(e) == Some(b'{') && keeps.contains(&e)) {
            for m in inner {
                sig[m] = true;
            }
        }
        k = e;
    }
    sig
}

/// Splits the result of preprocessing per chunk (lines: each chunk's start line (0-based), the last is the total line count).
/// None if the number of lines does not match the input
fn split_out(p: &Prep, lines: &[usize], fix: &[(u32, u32, i32)], want: &[bool]) -> Option<Vec<Option<ChunkOut>>> {
    split_out_with_spans(p, lines, fix, want, None).map(|(outs, _)| outs)
}

/// A wanted chunk's output spans (split_out_with_spans): its body's, and each piece's from the newline before it
type AbsChunkSpans = (crate::macro_spans::SpanFrag, Vec<crate::macro_spans::SpanFrag>);

/// split_out, and with the output's spans each wanted chunk's (AbsChunkSpans)
#[allow(clippy::type_complexity)]
fn split_out_with_spans(
    p: &Prep, lines: &[usize], fix: &[(u32, u32, i32)], want: &[bool], spans: Option<&MacroSpans>,
) -> Option<(Vec<Option<ChunkOut>>, Vec<Option<AbsChunkSpans>>)> {
    let total = lines[lines.len() - 1];
    let b = p.text.as_bytes();
    let mut nls: Vec<usize> = vec![];
    for (i, &c) in b.iter().enumerate() {
        if c == b'\n' {
            nls.push(i);
        }
    }
    // (Body: as many lines as the input. If things were moved, they come after the newline that follows it)
    let (body_end, tail) = match &p.moved {
        Some(info) => {
            let sep = *nls.get(total - 1)?;
            let t = &p.text[sep + 1..p.text.len().checked_sub(1)?];
            let mut pieces: Vec<(usize, String, usize)> = vec![];
            let mut at = 0usize;
            let tb = t.as_bytes();
            for &(line, nl) in info {
                // (The part containing nl newlines, and the separating newline that follows)
                let mut e = at;
                let mut seen = 0;
                while e < tb.len() && !(tb[e] == b'\n' && seen == nl) {
                    if tb[e] == b'\n' {
                        seen += 1;
                    }
                    e += 1;
                }
                // (and where it starts in the text, at the newline before it)
                pieces.push((line, t[at..e].to_string(), sep + at));
                at = e + 1;
            }
            (sep, pieces)
        }
        None => {
            if nls.len() != total - 1 {
                return None;
            }
            (b.len(), vec![])
        }
    };
    if nls.iter().filter(|&&x| x < body_end).count() != total - 1 {
        return None;
    }
    let line_start = |l: usize| -> usize { if l == 0 { 0 } else { nls[l - 1] + 1 } };
    let mut outs: Vec<Option<ChunkOut>> = vec![];
    let mut frags: Vec<Option<AbsChunkSpans>> = vec![];
    let sorted = spans.map_or((true, true), MacroSpans::locations_sorted);
    for j in 0..lines.len() - 1 {
        if !want[j] {
            outs.push(None);
            frags.push(None);
            continue;
        }
        let (l0, l1) = (lines[j], lines[j + 1]);
        let a = line_start(l0);
        let e = if l1 >= total { body_end } else { line_start(l1) };
        outs.push(Some(ChunkOut { text: p.text[a..e].to_string(), pieces: vec![], fix: vec![], spans: None }));
        frags.push(spans.map(|sp| (sp.frag_with(a, e, sorted), vec![])));
    }
    // (The moved items and the column fixes go to the chunk whose lines hold them, found by its first line: in their
    // order, as each chunk read all of them before)
    let chunk_of = |l: usize| -> Option<usize> {
        let j = lines.partition_point(|&x| x <= l).checked_sub(1)?;
        (j + 1 < lines.len() && l < lines[j + 1]).then_some(j)
    };
    for (line, t, at) in &tail {
        let Some(j) = chunk_of(*line) else { continue };
        let Some(c) = outs[j].as_mut() else { continue };
        // (Not used if a moved item runs past the end of the chunk)
        if *line + count_nl(t.as_bytes()) >= lines[j + 1] {
            return None;
        }
        c.pieces.push((*line - lines[j], t.clone()));
        if let (Some(sp), Some(f)) = (spans, frags[j].as_mut()) {
            f.1.push(sp.frag_with(*at, at + 1 + t.len(), sorted));
        }
    }
    for &(fl, col, cum) in fix {
        let l = fl as usize - 1;
        let Some(j) = chunk_of(l) else { continue };
        if let Some(c) = outs[j].as_mut() {
            c.fix.push(((l - lines[j]) as u32, col, cum));
        }
    }
    Some((outs, frags))
}

/// The prelude's name for std's `module::name` that std_renames renames (`fmt`, `Write`: `__FWr`): the trait a bound's
/// path names, for a path written either way (session's stricter_impl_bound)
pub fn std_rename_of(module: &str, name: &str) -> Option<&'static str> {
    STD_RENAMES.iter().find(|r| r.0 == module && r.1 == name).map(|r| r.2)
}

/// Rename them where they come from that module: `module::Name`, or `Name` imported by a `use` of that module (and
/// neither imported from elsewhere nor defined in the file). In the code only: a literal's or a comment's text stays
pub fn std_renames(src: &str) -> Option<String> {
    std_renames_with_tokens(src, &std::cell::OnceCell::new())
}

/// std_renames, with src's tokens in toks when it read them (to be read again by a later scan of src)
pub fn std_renames_with_tokens(src: &str, toks: &std::cell::OnceCell<std::sync::Arc<Vec<(u8, usize, usize)>>>) -> Option<String> {
    std_renames_edits(src, toks).map(|(out, _)| out)
}

/// std_renames_with_tokens, keeping its renames in memo (PrepMemo::spec_renames) for the record of the preparation of
/// its result
pub fn std_renames_noting(src: &str, toks: &std::cell::OnceCell<std::sync::Arc<Vec<(u8, usize, usize)>>>, memo: &mut PrepMemo) -> Option<String> {
    let r = std_renames_edits(src, toks);
    memo.spec_renames = Some(r.as_ref().map_or_else(Vec::new, |(_, e)| e.clone()));
    r.map(|(out, _)| out)
}

/// std_renames_with_tokens with its renames: (the place, the index of the rename in STD_RENAMES), in order
pub(crate) fn std_renames_edits(
    src: &str, toks: &std::cell::OnceCell<std::sync::Arc<Vec<(u8, usize, usize)>>>,
) -> Option<(String, Vec<(u32, u8)>)> {
    // A qualified path or an import from one of these modules needs a path separator.
    let b = src.as_bytes();
    let has = |w: &str| memchr::memmem::find(b, w.as_bytes()).is_some();
    if !has("::") {
        return None;
    }
    // (each module name is looked for once: this runs on every build)
    let has_atomic = has("atomic");
    let has_mpsc = has("mpsc");
    let has_fmt_write = has("Write") && has("fmt");
    let has_bt_entry = has("btree_map") && (has("Entry") || has("IterMut") || has("RangeMut"));
    let has_env = has("env") && (has("vars_os") || has("var_os"));
    let has_iter_once = has("Once") && has("iter");
    if !has_atomic && !has_mpsc && !has_fmt_write && !has_bt_entry && !has_env && !has_iter_once {
        return None;
    }
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = src.to_string();
    // (each rename's place: the names are replaced by names of their length, `out` in place, and its tokens are src's
    // worked out by these (lexer::note_rewrite))
    let mut edits: Vec<(usize, usize, usize)> = vec![];
    // (src's tokens (toks), when a name is to be renamed or a `use` is read)
    let scopes_base: std::cell::OnceCell<UseScopesBase> = std::cell::OnceCell::new();
    // (what follows each `mod` and `as` keyword, the words around it no identifier's: where a local module of a
    // rename's module name is declared or imported. Found once for every rename that asks, not again for each)
    let module_tails: std::cell::OnceCell<Vec<&str>> = std::cell::OnceCell::new();
    let module_tails = || module_tails.get_or_init(|| {
        let mut tails = vec![];
        for keyword in ["mod", "as"] {
            for at in memchr::memmem::find_iter(b, keyword.as_bytes()) {
                let end = at + keyword.len();
                if (at > 0 && is_id(b[at - 1])) || b.get(end).is_some_and(|&c| is_id(c)) {
                    continue;
                }
                tails.push(src[end..].trim_start());
            }
        }
        tails
    });
    // (the text of each `use`, from the keyword to its `;`: read by imports_from for every rename, found once)
    let use_texts: std::cell::OnceCell<Vec<&str>> = std::cell::OnceCell::new();
    let use_texts = || use_texts.get_or_init(|| {
        memchr::memmem::find_iter(b, b"use ").map(|i| {
            let u = &src[i + 4..];
            &u[..memchr::memchr(b';', u.as_bytes()).unwrap_or(u.len())]
        }).collect()
    });
    let mut renamed: Vec<(u32, u8)> = vec![];
    for (ri, &(m, name, to)) in STD_RENAMES.iter().enumerate() {
        if !(match m { "atomic" => has_atomic, "fmt" => has_fmt_write, "btree_map" => has_bt_entry, "env" => has_env, "iter" => has_iter_once, _ => has_mpsc })
            || !has(name)
        {
            continue;
        }
        // (nothing is renamed without a `m::name` path or a `use` that may import the name from m (imports_from
        // holds for every one the scans below take): those read the whole source several times, for a program that
        // has the name only otherwise (`Write` a variant, and `fmt` a module). A macro's expansion writes the path
        // spaced, `core :: fmt :: Write`: a crate's (build_workspace) is expanded before this rename (#264))
        let has_imports = imports_from(use_texts(), m, name);
        if !crate::lexer::may_have_module_function(src, m, name) && !has_imports {
            continue;
        }
        let local_module = module_tails().iter().any(|tail| {
            let starts_with_name = |name| tail.strip_prefix(name).is_some_and(|rest| rest.bytes().next().is_none_or(|c| !is_id(c)));
            tail.starts_with("/*") || tail.starts_with("//") || starts_with_name(m)
                || (m == "mpsc" && ["std", "core", "alloc"].into_iter().any(starts_with_name))
        });
        let scoped = (has_imports || local_module)
            .then(|| use_scopes(scopes_base.get_or_init(|| use_scopes_base(src, toks.get_or_init(|| crate::lexer::tokenize_shared(b)))), src, m, name));
        // (the places of this name to rename, read in the text the renames before it made; written after)
        let mut renames: Vec<usize> = vec![];
        let cb = out.as_bytes();
        let mut i = 0;
        let finder = memchr::memmem::Finder::new(name);
        while let Some(k) = finder.find(&cb[i..]) {
            let at = i + k;
            let end = at + name.len();
            let word = (at == 0 || !is_id(cb[at - 1])) && (end == cb.len() || !is_id(cb[end]));
            // All replacements preserve byte offsets. The lexer excludes comments and literal contents.
            let token = || {
                let t = toks.get_or_init(|| crate::lexer::tokenize_shared(b));
                let k = t.partition_point(|x| x.1 < at);
                t.get(k).is_some_and(|x| x.0 == 0 && x.1 == at).then_some((t.as_slice(), k))
            };
            let rename = word && scoped.as_ref().and_then(|sc| sc.rename_in_import(at))
                .unwrap_or_else(|| {
                    let follows_module = token().is_some_and(|(t, k)| {
                        if k < 3 || t[k - 3].0 != 0 || &src[t[k - 2].1..t[k - 1].2] != "::" {
                            return false;
                        }
                        let spelled = &src[t[k - 3].1..t[k - 3].2];
                        spelled.strip_prefix("r#").unwrap_or(spelled) == m
                    });
                    if follows_module {
                        token().is_some_and(|(t, k)| {
                            let (start, absolute) = qualified_path_start(src, t, k);
                            let root = &src[t[start].1..t[start].2];
                            if absolute || scoped.is_none() {
                                return m != "mpsc" || standard_root(root);
                            }
                            scoped.as_ref().is_some_and(|sc| {
                                let path = t[start..k].iter().step_by(3).map(|&(_, a, b)| &src[a..b]);
                                standard_rename_module(m, sc.module_path_at(at, path))
                            })
                        })
                    } else {
                        // (a definition of the name in the source is a binding of its own block (use_scopes): tokio's
                        // `struct Write` in one module leaves `use std::fmt::Write; impl Write for X` in another's fn)
                        // (by the tokens: a comment may stand between a path's `::` and the name, and an enum's
                        // variant of the name is declared, not a use of the import)
                        token().is_some_and(|(t, k)| {
                            !(k >= 2 && t[k - 1].0 == 1 && &src[t[k - 2].1..t[k - 1].2] == "::")
                                && scoped.as_ref().is_some_and(|sc| sc.bare_at(at) && !sc.variant_decl(src, t, k))
                        })
                    }
                });
            if rename && token().is_some() {
                renames.push(at);
            }
            i = end;
        }
        debug_assert!(name.len() == to.len());
        for at in renames {
            out.replace_range(at..at + name.len(), to);
            edits.push((at, at + name.len(), to.len()));
            renamed.push((at as u32, ri as u8));
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_unstable();
    renamed.sort_unstable();
    crate::lexer::note_rewrite(b, out.as_bytes(), &edits);
    Some((out, renamed))
}

/// The first token of an identifier path and whether it starts with `::`.
fn qualified_path_start(src: &str, toks: &[(u8, usize, usize)], mut k: usize) -> (usize, bool) {
    while k >= 2 && &src[toks[k - 2].1..toks[k - 1].2] == "::" {
        if k < 3 || toks[k - 3].0 != 0
            || matches!(&src[toks[k - 3].1..toks[k - 3].2], "as" | "return" | "break" | "in" | "let" | "ref" | "mut" | "dyn" | "impl" | "for")
        {
            return (k, true);
        }
        k -= 3;
    }
    (k, false)
}

fn standard_root(name: &str) -> bool {
    matches!(name.strip_prefix("r#").unwrap_or(name), "std" | "core" | "alloc")
}

fn standard_rename_module(module: &str, target: Option<ModuleTarget>) -> bool {
    match target {
        Some(ModuleTarget::Standard) => true,
        Some(ModuleTarget::Local(_)) => false,
        // Other renames still rely on indirect sources such as crate::loom's atomic reexports.
        None => module != "mpsc",
    }
}

#[derive(Clone, Copy)]
enum ModuleTarget {
    Local(Option<usize>),
    Standard,
}

/// The brace blocks of a source and the module and type bindings visible in each.
#[derive(Clone)]
struct UseScopes<'a> {
    /// (start, end, a module's body) of each block, in the order they open
    blocks: Vec<(usize, usize, bool)>,
    /// by block: the block it opens in (usize::MAX: none). The blocks nest, as their braces do
    parents: Vec<usize>,
    /// (from m, from elsewhere), by block: 0 the root, k + 1 the block k
    uses: Vec<(bool, bool)>,
    /// The blocks with a `use super::*;`: a module's body that has one sees its parent's imports
    super_globs: Vec<bool>,
    /// The blocks with a `use crate::*;`: a module's body that has one sees the crate root's imports (flume's
    /// select.rs, `self.2.store(true, Ordering::SeqCst)` with the root's `use std::sync::atomic::Ordering`)
    crate_globs: Vec<bool>,
    imports: Vec<(usize, usize)>,
    from_module: Vec<usize>,
    modules: Vec<(usize, &'a str, ModuleTarget)>,
    /// by block: whether it is an enum's body
    enum_bodies: Vec<bool>,
}

impl UseScopes<'_> {
    /// Inside an import, resolve a path segment from its own use-tree path.
    fn rename_in_import(&self, i: usize) -> Option<bool> {
        self.imports.iter().any(|&(start, end)| start <= i && i < end)
            .then(|| self.from_module.contains(&i))
    }

    /// The innermost block at byte i (0: none): the last one opened before i, or the nearest one it opens in that is
    /// still open at i (a block that holds i holds all opened inside it before i)
    fn block_at(&self, i: usize) -> usize {
        let mut k = match self.blocks.partition_point(|t| t.0 < i) {
            0 => return 0,
            n => n - 1,
        };
        while i >= self.blocks[k].1 {
            k = self.parents[k];
            if k == usize::MAX {
                return 0;
            }
        }
        k + 1
    }

    /// The blocks around byte i, the innermost first
    fn enclosing_blocks(&self, i: usize) -> impl Iterator<Item = (usize, bool)> + '_ {
        let mut slot = self.block_at(i);
        std::iter::from_fn(move || {
            let k = slot.checked_sub(1)?;
            slot = self.parents[k].wrapping_add(1);
            Some((k + 1, self.blocks[k].2))
        })
    }

    fn module_at(&self, slot: usize, name: &str) -> Option<ModuleTarget> {
        self.modules.iter().find_map(|&(scope, module, target)| {
            (scope == slot && module == name).then_some(target)
        })
    }

    fn relative_module_at(&self, i: usize, name: &str) -> Option<ModuleTarget> {
        if !self.modules.iter().any(|&(_, module, _)| module == name) {
            return None;
        }
        for (slot, module) in self.enclosing_blocks(i).chain(std::iter::once((0, false))) {
            if let Some(target) = self.module_at(slot, name) {
                return Some(target);
            }
            if module && !self.super_globs[slot] {
                break;
            }
        }
        None
    }

    fn module_path_at<'a>(&self, i: usize, path: impl Iterator<Item = &'a str>) -> Option<ModuleTarget> {
        let mut path = path.peekable();
        let root = path.next()?;
        let mut target = match root {
            "::" => path.next().filter(|name| standard_root(name)).map(|_| ModuleTarget::Standard)?,
            // (a workspace's library is in `pub mod name { .. }` (the session's load): `crate::fmt::Write` in it is
            // that block's `fmt`, not std's (jiff's own `fmt::Write`), where the root has no module of the name)
            "crate" => {
                let wrapper = self.enclosing_blocks(i).filter(|&(_, module)| module).last().map(|(slot, _)| slot);
                match (path.peek(), wrapper) {
                    (Some(&first), Some(slot)) if self.module_at(0, first).is_none() && self.module_at(slot, first).is_some() => {
                        ModuleTarget::Local(Some(slot))
                    }
                    _ => ModuleTarget::Local(Some(0)),
                }
            }
            "self" | "super" => {
                let mut modules = self.enclosing_blocks(i).filter_map(|(slot, module)| module.then_some(slot));
                let current = modules.next().unwrap_or(0);
                let slot = if root == "self" {
                    current
                } else {
                    let mut parent = modules.next().unwrap_or(0);
                    while path.next_if_eq(&"super").is_some() {
                        parent = modules.next().unwrap_or(0);
                    }
                    parent
                };
                ModuleTarget::Local(Some(slot))
            }
            "Self" => ModuleTarget::Local(None),
            first => self.relative_module_at(i, first)
                .or_else(|| standard_root(first).then_some(ModuleTarget::Standard))?,
        };
        for segment in path {
            target = match target {
                ModuleTarget::Local(Some(slot)) => self.module_at(slot, segment)?,
                _ => return Some(target),
            };
        }
        Some(target)
    }

    /// Whether token k is the name of a variant in its enum's declaration (`enum Op { Write, Read(u8) }`): directly
    /// in the enum's body, and in no parentheses or brackets of a variant's fields or attributes
    fn variant_decl(&self, src: &str, toks: &[(u8, usize, usize)], k: usize) -> bool {
        let slot = self.block_at(toks[k].1);
        if slot == 0 || !self.enum_bodies[slot - 1] {
            return false;
        }
        let open = self.blocks[slot - 1].0;
        let mut depth = 0i32;
        for &(kind, a, b) in toks[..k].iter().rev().take_while(|t| t.1 > open) {
            if kind == 1 {
                match &src[a..b] {
                    "(" | "[" => depth += 1,
                    ")" | "]" => depth -= 1,
                    _ => {}
                }
            }
        }
        depth == 0 && k >= 1 && toks[k - 1].0 == 1 && matches!(&src[toks[k - 1].1..toks[k - 1].2], "{" | "," | "]")
    }

    /// Resolve a bare name against the closest block that imports it.
    fn bare_at(&self, i: usize) -> bool {
        let mut blocks = self.enclosing_blocks(i);
        while let Some((slot, module)) = blocks.next() {
            let (from_m, other) = self.uses[slot];
            if from_m || other {
                return from_m && !other;
            }
            if module && self.crate_globs[slot] {
                // (the crate's root: the source's, or the outermost module's around it where the root imports
                // neither, a workspace's library in its `pub mod name { .. }` (module_path_at's `crate`))
                let (from_m, other) = self.uses[0];
                if !(from_m || other)
                    && let Some((outer, _)) = blocks.filter(|&(_, module)| module).last()
                {
                    let (from_m, other) = self.uses[outer];
                    return from_m && !other;
                }
                return from_m && !other;
            }
            if module && !self.super_globs[slot] {
                return false;
            }
        }
        let (from_m, other) = self.uses[0];
        from_m && !other
    }
}

/// Expand a `use` tree into the complete path and optional alias for each leaf.
fn use_leaves(u: &str) -> Vec<(Vec<&str>, Option<&str>)> {
    // (the tokens: identifiers, `::`, `{`, `}`, `,`, `*`)
    let mut toks: Vec<&str> = vec![];
    let b = u.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphanumeric() || c == b'_' {
            let s0 = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            toks.push(&u[s0..i]);
            continue;
        }
        if c == b':' && b.get(i + 1) == Some(&b':') {
            toks.push("::");
            i += 2;
            continue;
        }
        // (comments are whitespace: `use std::fmt::Write /* formatter */;`)
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let mut d = 0;
            while i < b.len() {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    d += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    d -= 1;
                    i += 2;
                    if d == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }
        if matches!(c, b'{' | b'}' | b',' | b'*') {
            toks.push(&u[i..i + 1]);
        }
        i += 1;
    }
    // (each leaf: its whole path, and the name it binds)
    let mut leaves: Vec<(Vec<&str>, Option<&str>)> = vec![];
    fn trees<'a>(toks: &[&'a str], mut k: usize, prefix: &[&'a str], out: &mut Vec<(Vec<&'a str>, Option<&'a str>)>) -> usize {
        loop {
            let mut path = prefix.to_vec();
            while k < toks.len() && !matches!(toks[k], "{" | "}" | "," | "*") {
                if toks[k] == "as" {
                    break;
                }
                if toks[k] != "::" || path.is_empty() {
                    path.push(toks[k]);
                }
                k += 1;
            }
            match toks.get(k).copied() {
                Some("{") => {
                    k = trees(toks, k + 1, &path, out);
                    // (past the group's `}`)
                    k += 1;
                }
                Some("*") => {
                    path.push("*");
                    out.push((path, None));
                    k += 1;
                }
                Some("as") => {
                    out.push((path, toks.get(k + 1).copied()));
                    k += 2;
                }
                _ => {
                    if path.len() > prefix.len() {
                        out.push((path, None));
                    }
                }
            }
            match toks.get(k).copied() {
                Some(",") => k += 1,
                _ => return k,
            }
        }
    }
    trees(&toks, 0, &[], &mut leaves);
    leaves
}

/// What a use tree imports of a name, from the standard module and from elsewhere.
fn classify_use<'a>(
    leaves: &[(Vec<&'a str>, Option<&'a str>)],
    m: &str,
    name: &str,
    mut std_path: impl FnMut(&[&str]) -> bool,
    mut from_module: impl FnMut(&'a str),
) -> (bool, bool) {
    let (mut from_m, mut other) = (false, false);
    for (p, alias) in leaves {
        for (idx, (previous, segment)) in p.iter().zip(p.iter().skip(1)).enumerate() {
            if *previous == m && *segment == name && std_path(&p[..=idx]) {
                from_module(segment);
            }
        }
        // (`Write::{self}` imports `Write`)
        let p = if p.len() > 1 && p.last() == Some(&"self") { &p[..p.len() - 1] } else { &p[..] };
        let Some((&last, pre)) = p.split_last() else { continue };
        let from = pre.last() == Some(&m) && std_path(pre);
        if last == "*" {
            from_m |= from;
            continue;
        }
        // (the name a leaf binds is its alias's, if it has one: `self::IoWrite as Write` binds `Write` to another
        // item; `fmt::Write as FmtWrite` binds none of the name)
        if alias.unwrap_or(last) != name {
            continue;
        }
        if from && last == name {
            from_m = true;
        } else {
            other = true;
        }
    }
    (from_m, other)
}

/// Some `use` (from the keyword to its `;`: uses, each `use ` of the source and what follows it to the next `;`) names
/// module m and the name, or m's glob: a cheap look before use_scopes tokenizes the source
fn imports_from(uses: &[&str], m: &str, name: &str) -> bool {
    let word = |u: &str, w: &str| u.match_indices(w).any(|(i, _)| {
        let b = u.as_bytes();
        let id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        (i == 0 || !id(b[i - 1])) && b.get(i + w.len()).is_none_or(|&c| !id(c))
    });
    uses.iter().any(|u| word(u, m) && (word(u, name) || u.contains('*')))
}

/// What use_scopes reads of a source whatever the module and the name: its blocks, its imports and local modules, and
/// its type definitions. std_renames takes several names of one source (the joined source of a crate and its
/// dependencies' interfaces, at each build): each of these scans of its tokens was made once for each name
struct UseScopesBase<'a> {
    sc: UseScopes<'a>,
    macro_blocks: Vec<bool>,
    imports: Vec<(usize, usize, Vec<(Vec<&'a str>, Option<&'a str>)>)>,
    /// (its name, its keyword's offset) of each `struct` / `enum` / `trait` / `type` / `union` definition
    definitions: Vec<(&'a str, usize)>,
}

#[cold]
#[inline(never)]
fn use_scopes_base<'a>(src: &'a str, toks: &[(u8, usize, usize)]) -> UseScopesBase<'a> {
    let b = src.as_bytes();
    let tk = |k: usize| &src[toks[k].1..toks[k].2];
    // (by bytes: these read each of the source's tokens, hundreds of thousands in a workspace's joined source. A
    // symbol token is one byte)
    let sym = |k: usize, c: u8| toks[k].0 == 1 && b[toks[k].1] == c;
    let word = |k: usize, w: &[u8]| toks[k].0 == 0 && &b[toks[k].1..toks[k].2] == w;
    // (every brace block, with whether it is a module's body: a `use` in a fn body is that body's)
    let mut blocks: Vec<(usize, usize, bool)> = vec![];
    let mut parents: Vec<usize> = vec![];
    // (a macro call's braces, `name! {` / `macro_rules! name {`: what they hold is the enclosing block's)
    let mut macro_blocks: Vec<bool> = vec![];
    let mut open: Vec<usize> = vec![];
    // (an enum's body: the first brace after the keyword, before any `;` or `}`)
    let mut enum_bodies: Vec<bool> = vec![];
    let mut after_enum = false;
    // (the `use` and `mod` keywords and those of the type definitions, read below once the blocks are known)
    let mut keywords: Vec<usize> = vec![];
    for (k, &(kind, a, e)) in toks.iter().enumerate() {
        if kind == 1 {
            match b[a] {
                b'{' => {
                    let is_mod = k >= 2 && toks[k - 1].0 == 0 && word(k - 2, b"mod");
                    parents.push(open.last().copied().unwrap_or(usize::MAX));
                    open.push(blocks.len());
                    blocks.push((a, b.len(), is_mod));
                    macro_blocks.push(k >= 1 && sym(k - 1, b'!') || k >= 2 && toks[k - 1].0 == 0 && sym(k - 2, b'!'));
                    enum_bodies.push(std::mem::take(&mut after_enum));
                }
                b'}' => {
                    after_enum = false;
                    if let Some(o) = open.pop() {
                        blocks[o].1 = a;
                    }
                }
                b';' => after_enum = false,
                _ => {}
            }
        } else if kind == 0 && matches!(e - a, 3..=6) {
            match &b[a..e] {
                b"enum" => {
                    after_enum = true;
                    keywords.push(k);
                }
                b"use" | b"mod" | b"struct" | b"trait" | b"type" | b"union" => keywords.push(k),
                _ => {}
            }
        }
    }
    let mut sc = UseScopes {
        uses: vec![(false, false); blocks.len() + 1],
        super_globs: vec![false; blocks.len() + 1],
        crate_globs: vec![false; blocks.len() + 1],
        blocks,
        parents,
        imports: vec![],
        from_module: vec![],
        modules: vec![],
        enum_bodies,
    };
    let mut imports = vec![];
    let mut definitions = vec![];
    // (the tokens a `use` holds, to its `;`, are no keywords of their own)
    let mut next = 0;
    for &k in &keywords {
        if k + 1 < toks.len() && toks[k + 1].0 == 0 && matches!(tk(k), "struct" | "enum" | "trait" | "type" | "union") {
            definitions.push((tk(k + 1), toks[k].1));
        }
        if k < next {
            continue;
        }
        if word(k, b"use") {
            let start = toks[k].2;
            let mut j = k + 1;
            while j < toks.len() && !sym(j, b';') {
                j += 1;
            }
            let end = toks.get(j).map_or(b.len(), |t| t.1);
            let tree = &src[start..end];
            let at = toks[k].1;
            let slot = sc.block_at(at);
            sc.imports.push((start, end));
            imports.push((at, slot, use_leaves(tree)));
            // (`use super::*;`: the module's parent's imports are its own too)
            let glob = || tree.chars().filter(|c| !c.is_whitespace());
            if glob().eq("super::*".chars()) {
                sc.super_globs[slot] = true;
            } else if glob().eq("crate::*".chars()) {
                sc.crate_globs[slot] = true;
            }
            next = j + 1;
        } else if word(k, b"mod") && toks.get(k + 2).is_some()
            && toks[k + 1].0 == 0 && (sym(k + 2, b'{') || sym(k + 2, b';'))
        {
            let body = sc.blocks.binary_search_by_key(&toks[k + 2].1, |t| t.0).ok().map(|index| index + 1);
            sc.modules.push((sc.block_at(toks[k].1), tk(k + 1), ModuleTarget::Local(body)));
        }
    }
    UseScopesBase { sc, macro_blocks, imports, definitions }
}

/// The scopes of the source (use_scopes_base) for the module `m` and the name `name`
fn use_scopes<'a>(base: &UseScopesBase<'a>, src: &'a str, m: &str, name: &str) -> UseScopes<'a> {
    let mut sc = base.sc.clone();
    let imports = &base.imports;
    // Declare direct standard imports first so a re-export may refer to one declared in a later module.
    for direct in [true, false] {
        for (at, slot, leaves) in imports {
            for (path, alias) in leaves {
                let Some((&last, parent)) = path.split_last() else { continue };
                let path = if last == "self" { parent } else { path.as_slice() };
                let Some(&last) = path.last() else { continue };
                let direct_path = matches!(path.first(), Some(&("::" | "std" | "core" | "alloc")));
                let binding = alias.unwrap_or(last);
                if binding == m && direct == direct_path
                    && let Some(target) = sc.module_path_at(*at, path.iter().copied())
                {
                    sc.modules.push((*slot, binding, target));
                }
            }
        }
    }
    for &(at, slot, ref leaves) in imports {
        let mut segments = vec![];
        let (from_m, elsewhere) = classify_use(leaves, m, name,
            |path| standard_rename_module(m, sc.module_path_at(at, path.iter().copied())),
            |segment| segments.push(segment.as_ptr().addr() - src.as_ptr().addr()));
        sc.from_module.extend(segments);
        sc.uses[slot].0 |= from_m;
        sc.uses[slot].1 |= elsewhere;
    }
    // (a definition of the name is its block's binding, and not from m: the name is the definition's there and in
    // the blocks inside, and an import in another module or in a fn's body is still that scope's)
    for &(_, at) in base.definitions.iter().filter(|d| d.0 == name) {
        let slot = sc.enclosing_blocks(at).map(|(slot, _)| slot).find(|&slot| !base.macro_blocks[slot - 1]).unwrap_or(0);
        sc.uses[slot].1 = true;
    }
    sc
}

/// Where the items moved out of function bodies came from (Prep::moved), for the source `prep` is given: their
/// lines past the input's last one are theirs. None when nothing was moved
pub fn moved_lines(src: &str, crates: &[String], cfg: Option<&crate::cfg::CfgSet>) -> Option<Vec<(usize, usize)>> {
    let start = file_start(src);
    let src: &str = start.as_deref().unwrap_or(src);
    prep_full(src, crates, &mut vec![], cfg).ok()?.moved
}

/// Preprocessing (incremental). Column shifts are added to fix
pub fn prep(src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, memo: &mut PrepMemo) -> R<String> {
    memo.calls += 1;
    memo.inc = false;
    let start = file_start(src);
    let src: &str = start.as_deref().unwrap_or(src);
    if (memo.spec_keep || memo.spec_real.is_some()) && memo.rmeta.is_empty() && !memo.keep_first {
        memo.forget();
        return spec_prep(src, crates, fix, cfg, memo, None, None);
    }
    // Once an expansion changes attribute or module scopes, keep a complete source for those scopes
    // across edits. A reduced source omits the unchanged expansions that define them.
    let needs_scope_source = memo.expanded_lint_source.is_some() || memo.module_scope_source.is_some();
    if needs_scope_source {
        memo.forget();
    }
    if !memo.rmeta.is_empty()
        && !needs_scope_source
        && !memo.keep_first
        && let Some((text, fx, _, _)) = prep_reusing(src, crates, cfg, &memo.rmeta, memo.rmeta_from, None)?
    {
        if memo.verifying {
            let mut f2 = vec![];
            let full = marked(prep_full(src, crates, &mut f2, cfg)?);
            // (the shifts of each line in the same order: chunk by chunk, the lines' order differs, which no reader
            // of them sees (SrcMap::fix_col))
            let by_line = |f: &[(u32, u32, i32)]| {
                let mut f = f.to_vec();
                f.sort_by_key(|x| x.0);
                f
            };
            if full != text || by_line(&f2) != by_line(&fx) {
                if let Ok(p) = std::env::var("ZUSTC_PREP_VERIFY_DUMP") {
                    let _ = std::fs::write(format!("{p}.rmeta"), &text);
                    let _ = std::fs::write(format!("{p}.full"), &full);
                    let _ = std::fs::write(format!("{p}.rmeta.fix"), format!("{fx:?}"));
                    let _ = std::fs::write(format!("{p}.full.fix"), format!("{f2:?}"));
                }
                return Err("internal: preprocessing with the dependencies' prepared interfaces differs from the full preprocessing".into());
            }
        }
        fix.extend(fx);
        return Ok(text);
    }
    if needs_scope_source || std::env::var_os("ZUSTC_NO_PREP_INC").is_some() || (memo.calls == 1 && !memo.keep_first && std::env::var_os("ZUSTC_PREP_VERIFY").is_none()) {
        return prep_full_with_spans(src, crates, fix, cfg, None, None, memo.expanded).map(|p| remember_scope_source(p, memo));
    }
    let r = prep_inc(src, crates, cfg, memo);
    let (text, fx) = match r {
        Ok(Some(x)) => x,
        Ok(None) => {
            memo.forget();
            return prep_full_with_spans(src, crates, fix, cfg, None, None, memo.expanded).map(|p| remember_scope_source(p, memo));
        }
        Err(e) => {
            memo.forget();
            return Err(e);
        }
    };
    if std::env::var_os("ZUSTC_PREP_VERIFY").is_some() {
        let mut f2 = vec![];
        let full = marked(prep_full(src, crates, &mut f2, cfg)?);
        if full != text || f2 != fx {
            if let Ok(p) = std::env::var("ZUSTC_PREP_VERIFY_DUMP") {
                let _ = std::fs::write(format!("{p}.inc"), &text);
                let _ = std::fs::write(format!("{p}.full"), &full);
            }
            return Err("internal: incremental preprocessing differs from the full preprocessing".into());
        }
    }
    fix.extend(fx);
    Ok(text)
}

pub(crate) fn prep_with_spans(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, memo: &mut PrepMemo, spans: Option<&mut MacroSpans>,
) -> R<String> {
    if let Some((whole, mut origins)) = memo.verify_source.take() {
        // The reference and reused preparations must both see every
        // declaration, including variants omitted in the consumer. Their
        // output and shifts are for comparison only.
        let mut check = PrepMemo {
            rmeta: memo.rmeta.clone(), rmeta_from: memo.rmeta_from, expanded: memo.expanded,
            verifying: true, ..PrepMemo::default()
        };
        let renamed = std_renames(&whole);
        prepare_input(renamed.as_deref().unwrap_or(&whole), crates, &mut vec![], cfg, &mut check, origins.as_mut())?;
    }
    prepare_input(src, crates, fix, cfg, memo, spans)
}

fn prepare_input(
    src: &str, crates: &[String], fix: &mut Vec<(u32, u32, i32)>, cfg: Option<&crate::cfg::CfgSet>, memo: &mut PrepMemo, spans: Option<&mut MacroSpans>,
) -> R<String> {
    let Some(spans) = spans else { return prep(src, crates, fix, cfg, memo) };
    memo.calls += 1;
    memo.inc = false;
    memo.forget();
    if src.starts_with('\u{feff}') {
        spans.rewrite([(0, 3, 0)]);
    }
    let start = file_start(src);
    let scope_lines = (memo.rmeta_from > 0).then_some(memo.rmeta_from);
    // (the dependencies' prepared interfaces, their chunks' output spans with them, as prep takes them without spans)
    let needs_scope_source = memo.expanded_lint_source.is_some() || memo.module_scope_source.is_some();
    // A span-aware preparation does not retain incremental chunks.
    // An editor session can still reuse the interfaces' span patterns.
    if !memo.rmeta.is_empty() && !needs_scope_source {
        let src1 = start.as_deref().unwrap_or(src);
        let mut out = spans.clone();
        if let Some((text, fx, _, _)) = prep_reusing(src1, crates, cfg, &memo.rmeta, memo.rmeta_from, Some(&mut out))? {
            if memo.verifying {
                let mut f2 = vec![];
                let mut sp2 = spans.clone();
                let p = prep_full_with_spans(src1, crates, &mut f2, cfg, Some(&mut sp2), scope_lines, memo.expanded)?;
                let full = marked_with_spans(p, Some(&mut sp2));
                sp2.normalize();
                let by_line = |f: &[(u32, u32, i32)]| {
                    let mut f = f.to_vec();
                    f.sort_by_key(|x| x.0);
                    f
                };
                if full != text || by_line(&f2) != by_line(&fx) || sp2 != out {
                    if let Ok(p) = std::env::var("ZUSTC_PREP_VERIFY_DUMP") {
                        let _ = std::fs::write(format!("{p}.rmeta"), &text);
                        let _ = std::fs::write(format!("{p}.full"), &full);
                        let _ = std::fs::write(format!("{p}.rmeta.spans"), out.to_text().replace(' ', "\n"));
                        let _ = std::fs::write(format!("{p}.full.spans"), sp2.to_text().replace(' ', "\n"));
                    }
                    let what = if full != text { "text" } else if sp2 != out { "macro spans" } else { "column shifts" };
                    return Err(format!("internal: preprocessing with the dependencies' prepared interfaces differs from the full preprocessing ({what})").into());
                }
            }
            fix.extend(fx);
            *spans = out;
            return Ok(text);
        }
    }
    if memo.spec_keep || memo.spec_real.is_some() {
        return spec_prep(start.as_deref().unwrap_or(src), crates, fix, cfg, memo, Some(spans), scope_lines);
    }
    let mut p = prep_full_with_spans(start.as_deref().unwrap_or(src), crates, fix, cfg, Some(spans), scope_lines, memo.expanded)?;
    memo.expanded_lint_source = p.expanded_lint_source.take();
    memo.module_scope_source = p.module_scope_source.take();
    Ok(marked_with_spans(p, Some(spans)))
}

fn remember_scope_source(mut prepared: Prep, memo: &mut PrepMemo) -> String {
    memo.expanded_lint_source = prepared.expanded_lint_source.take();
    memo.module_scope_source = prepared.module_scope_source.take();
    marked(prepared)
}

/// Incremental preprocessing: (body, column shifts). Err if preprocessing fails, Ok(None) if it cannot be used (the caller preprocesses the whole)
fn prep_inc(src: &str, crates: &[String], cfg: Option<&crate::cfg::CfgSet>, memo: &mut PrepMemo) -> R<Option<(String, Vec<(u32, u32, i32)>)>> {
    let mut key = FNV0;
    for c in crates {
        key = fnv(mix(key, 1), c.as_bytes());
    }
    if let Some(c) = cfg {
        key = fnv(mix(key, 2), format!("{c:?}").as_bytes());
    }
    if memo.key != key {
        memo.forget();
        memo.key = key;
    }
    let log = std::env::var_os("ZUSTC_PREP_LOG").is_some();
    let (starts, balanced) = chunk_starts(src, &mut memo.chunks);
    if !balanced {
        return Ok(None);
    }
    if log {
        eprintln!("prep: {} chunks", starts.len());
    }
    let sb = src.as_bytes();
    // (Chunk start lines, and the total line count)
    let mut lines: Vec<usize> = Vec::with_capacity(starts.len() + 1);
    let mut line = 0usize;
    let mut at = 0usize;
    for &(st, _) in &starts {
        line += count_nl(&sb[at..st]);
        at = st;
        lines.push(line);
    }
    lines.push(line + count_nl(&sb[at..]) + 1);
    let nchunk = starts.len();
    let text_of = |j: usize| -> &str {
        let e = if j + 1 < nchunk { starts[j + 1].0 } else { src.len() };
        &src[starts[j].0..e]
    };
    let mut hs: Vec<u64> = Vec::with_capacity(nchunk);
    for j in 0..nchunk {
        hs.push(fnv(FNV0, text_of(j).as_bytes()));
    }
    // (a source whose delimiters do not match is preprocessed whole, which moves no item out of a body
    // (hoist_parts_at): a source of the changed chunks and the others' skeletons might match where it does not.
    // What is left of each chunk's, read once per chunk, is matched in order: a chunk can start inside an `impl`,
    // whose `{` an earlier one has)
    let mut new_delims: FxMap<u64, Option<Vec<u8>>> = FxMap::default();
    let mut open: Vec<u8> = vec![];
    for j in 0..nchunk {
        let left = match memo.delims.get(&hs[j]) {
            Some(l) => l.clone(),
            None => lexer::delims_left(text_of(j)),
        };
        let Some(l) = &left else { return Ok(None) };
        for &c in l {
            if matches!(c, b'(' | b'[' | b'{') {
                open.push(c);
            } else if open.pop() != Some(lexer::opener_of(c)) {
                return Ok(None);
            }
        }
        new_delims.insert(hs[j], left);
    }
    if !open.is_empty() {
        return Ok(None);
    }
    memo.delims = new_delims;
    // Macro names, and those whose calls make no item
    let mut names: Vec<String> = vec![];
    let mut defs: Vec<MacroDef> = vec![];
    let mut new_names: FxMap<u64, Vec<MacroDef>> = FxMap::default();
    for j in 0..nchunk {
        let v = match memo.names.get(&hs[j]) {
            Some(v) => v.clone(),
            None => macro_defs(text_of(j)),
        };
        for x in &v {
            if !names.contains(&x.name) {
                names.push(x.name.clone());
            }
            defs.push(x.clone());
        }
        new_names.insert(hs[j], v);
    }
    memo.names = new_names;
    names.sort();
    let free = item_free(&defs, &names);
    let mut nh = FNV0;
    for x in &names {
        nh = fnv(mix(nh, 3), x.as_bytes());
    }
    for x in &free {
        nh = fnv(mix(nh, 4), x.as_bytes());
    }
    // Skeletons, and the hash of the whole
    let mut fp = mix(key, nh);
    let mut new_skel: FxMap<(u64, u64), (String, u64, bool)> = FxMap::default();
    for j in 0..nchunk {
        let k = (hs[j], nh);
        let e = match memo.skel.remove(&k) {
            Some(e) => e,
            None => match new_skel.get(&k) {
                Some(e) => (e.0.clone(), e.1, e.2),
                None => {
                    skeleton(text_of(j), &names, &free)
                }
            },
        };
        if e.2 {
            return Ok(None);
        }
        fp = mix(mix(fp, starts[j].1), e.1);
        new_skel.insert(k, e);
    }
    memo.skel = new_skel;
    if log {
        eprintln!("prep: same fp: {}", memo.fp == fp);
    }
    // (Keys of chunk results)
    let mut occ: FxMap<(u64, u64), u32> = FxMap::default();
    let mut keys: Vec<(u64, u64, u32)> = Vec::with_capacity(nchunk);
    for j in 0..nchunk {
        let c = occ.entry((hs[j], starts[j].1)).or_insert(0);
        keys.push((hs[j], starts[j].1, *c));
        *c += 1;
    }
    let mut outs: Vec<Option<ChunkOut>> = (0..nchunk).map(|_| None).collect();
    let warm = memo.fp == fp && !memo.out.is_empty();
    // An edit that changes item heads invalidates the session's chunks,
    // but a dependency can still supply a matching interface chunk.
    // Never substitute the consumer's own text from an interface.
    let mut reused = false;
    if warm || !memo.rmeta.is_empty() {
        for j in 0..nchunk {
            if warm {
                outs[j] = memo.out.remove(&keys[j]);
            }
            if outs[j].is_none() && lines[j] >= memo.rmeta_from {
                let key = (hs[j], starts[j].1);
                if let Some(chunk) = memo.rmeta.iter().find_map(|dep| dep.out.get(&key)) {
                    let out = &chunk.out;
                    outs[j] = Some(ChunkOut {
                        text: out.text.clone(), pieces: out.pieces.clone(), fix: out.fix.clone(), spans: None,
                    });
                    reused = true;
                }
            }
        }
    }
    if warm || reused {
        memo.inc = true;
        let missing: Vec<bool> = outs.iter().map(Option::is_none).collect();
        if missing.iter().any(|&m| m) {
            // Preprocess a source where only the changed chunks stay as they are and the rest is skeleton, and cut out the changed chunks' lines
            let mut red = String::with_capacity(src.len() / 2);
            for j in 0..nchunk {
                if missing[j] {
                    red.push_str(text_of(j));
                } else {
                    match memo.skel.get(&(hs[j], nh)) {
                        Some(e) => red.push_str(&e.0),
                        None => return Ok(None),
                    }
                }
            }
            if log {
                let nm = missing.iter().filter(|&&x| x).count();
                eprintln!("prep: {nm} changed, reduced {} of {} bytes", red.len(), src.len());
            }
            let mut f = vec![];
            let p = match prep_full(&red, crates, &mut f, cfg) {
                Ok(p) => p,
                Err(_) => return Ok(None),
            };
            if p.keeps_scope_source() {
                return Ok(None);
            }
            let Some(got) = split_out(&p, &lines, &f, &missing) else { return Ok(None) };
            for (j, g) in got.into_iter().enumerate() {
                if let Some(g) = g {
                    outs[j] = Some(g);
                }
            }
        }
    } else {
        let mut f = vec![];
        let p = prep_full(src, crates, &mut f, cfg)?;
        if p.keeps_scope_source() {
            memo.forget();
            return Ok(Some((remember_scope_source(p, memo), f)));
        }
        let all = vec![true; nchunk];
        let Some(got) = split_out(&p, &lines, &f, &all) else { return Ok(None) };
        outs = got;
    }
    memo.fp = fp;
    let Some(got) = outs.iter().map(Option::as_ref).collect::<Option<Vec<&ChunkOut>>>() else { return Ok(None) };
    let (text, fx) = assemble(&got, &lines, src.len());
    memo.out = FxMap::default();
    for (j, o) in outs.into_iter().enumerate() {
        if let Some(o) = o {
            memo.out.insert(keys[j], o);
        }
    }
    Ok(Some((text, fx)))
}

/// The text and the column shifts of the chunks' results, in order (lines: each chunk's start line)
fn assemble(outs: &[&ChunkOut], lines: &[usize], len: usize) -> (String, Vec<(u32, u32, i32)>) {
    let mut text = String::with_capacity(len + 64);
    let mut pieces: Vec<(usize, &str)> = vec![];
    let mut fx: Vec<(u32, u32, i32)> = vec![];
    for (j, o) in outs.iter().enumerate() {
        text.push_str(&o.text);
        for (l, p) in &o.pieces {
            pieces.push((lines[j] + l, p));
        }
        for &(l, c, d) in &o.fix {
            fx.push((l + lines[j] as u32 + 1, c, d));
        }
    }
    if !pieces.is_empty() {
        for (l, p) in &pieces {
            text.push('\n');
            text.push_str(&hoist_mark(*l));
            text.push_str(p);
        }
        text.push('\n');
    }
    (text, fx)
}

/// The spans of what assemble makes of the chunks' outputs (each one's AbsChunkSpans): the bodies in order, then
/// each piece from the newline before it, and the newline after the last one the root's (the marks are the
/// caller's to insert)
fn assemble_spans(outs: &[&ChunkOut], frags: &[crate::macro_spans::SpanFrag], pieces: &[(usize, &crate::macro_spans::SpanFrag)], like: &MacroSpans) -> MacroSpans {
    let mut sp = like.empty_like();
    let mut at = 0usize;
    for (o, f) in outs.iter().zip(frags) {
        sp.push_frag(at, f);
        at += o.text.len();
    }
    if !pieces.is_empty() {
        for &(len, f) in pieces {
            sp.push_frag(at, f);
            at += 1 + len;
        }
        sp.push_origin(at, like.root_origin());
    }
    sp
}

/// A crate's interface preprocessed with its dependencies' prepared ones (src: the dependencies' interfaces, then
/// its own last, from line `from` (0-based) on): its chunks' results. None when that cannot be used. With spans
/// (src's, where its crates' texts carry their own), the chunks' output spans too
pub fn rmeta(src: &str, crates: &[String], cfg: Option<&crate::cfg::CfgSet>, deps: &[std::sync::Arc<Rmeta>], from: usize) -> R<Option<Rmeta>> {
    rmeta_with_spans(src, crates, cfg, deps, from, None)
}

pub fn rmeta_with_spans(
    src: &str, crates: &[String], cfg: Option<&crate::cfg::CfgSet>, deps: &[std::sync::Arc<Rmeta>], from: usize, spans: Option<MacroSpans>,
) -> R<Option<Rmeta>> {
    let renamed = std_renames(src);
    let src: &str = renamed.as_deref().unwrap_or(src);
    let mut spans = spans;
    let Some((_, _, made, starts)) = prep_reusing(src, crates, cfg, deps, 0, spans.as_mut())? else { return Ok(None) };
    let mut out = FxMap::default();
    let index = InterfaceIndex::new(src, from, &starts);
    for MadeChunk { line, key, out: o, range, delimiters } in made {
        if line >= from {
            let skeleton = InterfaceSkeleton::new(&src[range]);
            out.insert(key, InterfaceChunk { out: o, delimiters, skeleton });
        }
    }
    Ok(Some(Rmeta { out, index }))
}

struct MadeChunk {
    line: usize,
    key: (u64, u64),
    out: ChunkOut,
    range: std::ops::Range<usize>,
    delimiters: Vec<u8>,
}

type Reused = (String, Vec<(u32, u32, i32)>, Vec<MadeChunk>, Vec<(usize, u64)>);

/// Preprocessing that takes the chunks the dependencies' prepared interfaces hold (from line `from` (0-based) on)
/// as they are: the other chunks are preprocessed in a source where those are skeletons (as prep_inc does with the
/// unchanged ones). (text, column shifts, the chunks preprocessed here: (start line, key, result)); Ok(None) if it
/// cannot be used (the caller preprocesses the whole). With spans (src's), they become the text's, as
/// prep_full_with_spans and marked_with_spans make them (normalized), and a chunk is taken only with its output
/// spans, for input spans of the same pattern (InPattern)
fn prep_reusing(
    src: &str, crates: &[String], cfg: Option<&crate::cfg::CfgSet>, deps: &[std::sync::Arc<Rmeta>], from: usize,
    spans: Option<&mut MacroSpans>,
) -> R<Option<Reused>> {
    use std::borrow::Cow;
    let starts = match interface_starts(src, deps, from) {
        Some(starts) => starts,
        None => {
            let (starts, balanced) = chunk_starts(src, &mut None);
            if !balanced { return Ok(None); }
            starts
        }
    };
    let sb = src.as_bytes();
    let mut lines: Vec<usize> = Vec::with_capacity(starts.len() + 1);
    let (mut line, mut at) = (0usize, 0usize);
    for &(st, _) in &starts {
        line += count_nl(&sb[at..st]);
        at = st;
        lines.push(line);
    }
    lines.push(line + count_nl(&sb[at..]) + 1);
    let nchunk = starts.len();
    let end_of = |j: usize| if j + 1 < nchunk { starts[j + 1].0 } else { src.len() };
    let text_of = |j: usize| -> &str { &src[starts[j].0..end_of(j)] };
    let hs: Vec<u64> = (0..nchunk).map(|j| fnv(FNV0, text_of(j).as_bytes())).collect();
    // (each chunk's input spans: what its key adds, and the origins its output's are told by)
    let pats: Vec<InPattern> = match spans.as_deref() {
        Some(sp) => {
            let sorted = sp.locations_sorted();
            (0..nchunk).map(|j| in_pattern(sp, sorted, text_of(j), starts[j].0, lines[j] as u32 + 1)).collect()
        }
        None => vec![],
    };
    let key_of = |j: usize| (hs[j], starts[j].1 ^ pats.get(j).map_or(0, |p| p.key));
    // (the delimiters must match chunk by chunk, as in prep_inc: a skeleton keeps a chunk's)
    let mut open: Vec<u8> = vec![];
    let mut hits = Vec::with_capacity(nchunk);
    let mut delimiters = Vec::with_capacity(nchunk);
    for j in 0..nchunk {
        let hit = (lines[j] >= from).then(|| deps.iter().find_map(|d| d.out.get(&key_of(j)))).flatten();
        hits.push(hit);
        let left = match hit {
            Some(chunk) => Cow::Borrowed(chunk.delimiters.as_slice()),
            None => {
                let Some(l) = lexer::delims_left(text_of(j)) else { return Ok(None) };
                Cow::Owned(l)
            }
        };
        for &c in left.iter() {
            if matches!(c, b'(' | b'[' | b'{') {
                open.push(c);
            } else if open.pop() != Some(lexer::opener_of(c)) {
                return Ok(None);
            }
        }
        delimiters.push(left);
    }
    if !open.is_empty() {
        return Ok(None);
    }
    let mut names: Vec<String> = vec![];
    let mut defs: Vec<MacroDef> = vec![];
    for j in 0..nchunk {
        for x in macro_defs(text_of(j)) {
            if !names.contains(&x.name) {
                names.push(x.name.clone());
            }
            defs.push(x);
        }
    }
    names.sort();
    let free = item_free(&defs, &names);
    let root = spans.as_deref().map(MacroSpans::root_origin);
    // (a chunk a dependency holds: its result, and the skeleton that stands for it; with spans, its output spans told
    // by its input's)
    let mut reused: Vec<Option<(&ChunkOut, Cow<'_, str>)>> = Vec::with_capacity(nchunk);
    let mut reused_spans: Vec<Option<AbsChunkSpans>> = (0..nchunk).map(|_| None).collect();
    for j in 0..nchunk {
        let hit = match (hits[j], root) {
            (Some(o), Some(root)) => {
                let line1 = lines[j] as u32 + 1;
                let origins = &pats[j].origins;
                let got = o.out.spans.as_ref().and_then(|sp| {
                    let body = decode_frag(&sp.body, origins, root, line1)?;
                    let pieces = sp.pieces.iter().map(|f| decode_frag(f, origins, root, line1)).collect::<Option<Vec<_>>>()?;
                    Some((body, pieces))
                });
                match got {
                    Some(g) => {
                        reused_spans[j] = Some(g);
                        Some(o)
                    }
                    None => None,
                }
            }
            (hit, _) => hit,
        };
        reused.push(hit.and_then(|chunk| {
            let sk = match chunk.skeleton.cached(text_of(j), &names) {
                Some(sk) => Cow::Borrowed(sk),
                None => {
                    let (sk, _, keeps) = skeleton(text_of(j), &names, &free);
                    if keeps { return None; }
                    Cow::Owned(sk)
                }
            };
            Some((&chunk.out, sk))
        }));
        if reused[j].is_none() {
            reused_spans[j] = None;
        }
    }
    let missing: Vec<bool> = reused.iter().map(Option::is_none).collect();
    let mut made: Vec<Option<ChunkOut>> = (0..nchunk).map(|_| None).collect();
    let mut made_spans: Vec<Option<AbsChunkSpans>> = (0..nchunk).map(|_| None).collect();
    if missing.iter().any(|&m| m) {
        let mut red = String::with_capacity(src.len() / 2);
        // (the reduced source's spans: a preprocessed chunk's own, from the input's, at its place there)
        let mut red_spans = spans.as_deref().map(MacroSpans::empty_like);
        for (j, r) in reused.iter().enumerate() {
            match r {
                Some((_, sk)) => red.push_str(sk),
                None => {
                    if let (Some(rs), Some(sp)) = (red_spans.as_mut(), spans.as_deref()) {
                        rs.copy_into_tail(red.len(), sp, starts[j].0, text_of(j).len());
                    }
                    red.push_str(text_of(j))
                }
            }
        }
        let mut f = vec![];
        // Only the current crate uses its item positions for aggregate trait lookup.
        // An interface being prepared for storage has no current-crate callers.
        let p = match prep_full_with_spans(&red, crates, &mut f, cfg, red_spans.as_mut(), Some(from), false) {
            Ok(p) => p,
            Err(_) => return Ok(None),
        };
        if p.keeps_scope_source() {
            return Ok(None);
        }
        let Some((got, frags)) = split_out_with_spans(&p, &lines, &f, &missing, red_spans.as_ref()) else { return Ok(None) };
        made = got;
        made_spans = frags;
    }
    let mut outs: Vec<&ChunkOut> = Vec::with_capacity(nchunk);
    for j in 0..nchunk {
        match (&reused[j], &made[j]) {
            (Some((o, _)), _) => outs.push(o),
            (None, Some(o)) => outs.push(o),
            (None, None) => return Ok(None),
        }
    }
    let (text, fx) = assemble(&outs, &lines, src.len());
    if let (Some(sp), Some(root)) = (spans, root) {
        let mut bodies = Vec::with_capacity(nchunk);
        let mut pieces: Vec<(usize, &crate::macro_spans::SpanFrag)> = vec![];
        for j in 0..nchunk {
            let Some((body, ps)) = reused_spans[j].as_ref().or(made_spans[j].as_ref()) else { return Ok(None) };
            if ps.len() != outs[j].pieces.len() {
                return Ok(None);
            }
            bodies.push(body.clone());
            for (f, (_, t)) in ps.iter().zip(&outs[j].pieces) {
                pieces.push((t.len(), f));
            }
        }
        let mut out = assemble_spans(&outs, &bodies, &pieces, sp);
        // (the marks assemble wrote before the pieces, each after the newline before its piece: inserted text, which
        // takes the origin at the piece's start, as marked_with_spans gives it)
        if !pieces.is_empty() {
            let mut edits = Vec::with_capacity(pieces.len());
            let mut at: usize = outs.iter().map(|o| o.text.len()).sum();
            let mut k = 0;
            for (j, o) in outs.iter().enumerate() {
                for (l, t) in &o.pieces {
                    edits.push((at + 1, at + 1, hoist_mark(lines[j] + l).len()));
                    at += 1 + t.len();
                    k += 1;
                }
            }
            debug_assert_eq!(k, pieces.len());
            out.rewrite(edits);
        }
        out.normalize();
        // (the outputs made here, told by their inputs for a prepared interface: none if one cannot be)
        for j in 0..nchunk {
            if let (Some(o), Some((body, ps))) = (made[j].as_mut(), made_spans[j].as_ref()) {
                let line1 = lines[j] as u32 + 1;
                let origins = &pats[j].origins;
                o.spans = encode_frag(body, origins, root, line1).and_then(|body| {
                    let pieces = ps.iter().map(|f| encode_frag(f, origins, root, line1)).collect::<Option<Vec<_>>>()?;
                    Some(ChunkSpans { body, pieces })
                });
            }
        }
        *sp = out;
    }
    let made = made.into_iter().zip(delimiters).enumerate().filter_map(|(j, (o, left))| {
        o.map(|out| MadeChunk {
            line: lines[j], key: key_of(j), out, range: starts[j].0..end_of(j), delimiters: left.into_owned(),
        })
    }).collect();
    Ok(Some((text, fx, made, starts)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn skeleton_keeps_thread_local_initializers_for_other_chunks() {
        let cached = "thread_local!(static A: usize = const { 1 }; static B: usize = 2;);";
        let fresh = "std::thread_local! { static C: usize = 3; }";
        let reduced = format!("{}\n{fresh}", super::skeleton(cached, &[], &[]).0);
        let expanded = crate::lexer::expand_thread_local(&reduced).unwrap();
        for name in ["A__tk", "B__tk", "C__tk"] {
            assert!(expanded.contains(name), "{expanded}");
        }
    }

    /// A lifetime's name in a signature, `&'static [&'static str]`, is no `static` item: the `=` of a match arm after
    /// it was taken for its initializer's, and the body blanked to the chunk's end, its closing brace too
    #[test]
    fn skeleton_reads_a_lifetime_as_no_static() {
        use super::skeleton;
        let t = "fn f(n: &'static [&'static str]) -> usize {\n    match n.len() {\n        0 => 0,\n        k => k,\n    }\n}\n";
        let plain = "fn f(n: &[&str]) -> usize {\n    match n.len() {\n        0 => 0,\n        k => k,\n    }\n}\n";
        assert_eq!(skeleton(t, &[], &[]).0, skeleton(plain, &[], &[]).0);
        assert!(skeleton(t, &[], &[]).0.trim_end().ends_with('}'));
    }

    /// A raw pointer's `const` in a signature, `*const Entry` (syn's Cursor::create), and a const generic's are no
    /// `const` items: the `=` of a `while let` after it was taken for an initializer's, and the body blanked to the
    /// chunk's end, its braces too, so a dependent's reduced source did not balance
    #[test]
    fn skeleton_reads_a_raw_pointer_as_no_const() {
        use super::skeleton;
        let t = "unsafe fn f(mut p: *const u8, e: *const u8) -> u8 {\n    while let 0 = unsafe { *p } {\n        p = e;\n    }\n    0\n}\n";
        let plain = "unsafe fn f(mut p: P, e: P) -> u8 {\n    while let 0 = unsafe { *p } {\n        p = e;\n    }\n    0\n}\n";
        assert_eq!(skeleton(t, &[], &[]).0, skeleton(plain, &[], &[]).0);
        assert!(skeleton(t, &[], &[]).0.trim_end().ends_with('}'));
        let g = "fn g<const N: usize, const M: usize>() -> usize {\n    if let 1 = N { M } else { 0 }\n}\n";
        assert!(skeleton(g, &[], &[]).0.trim_end().ends_with('}'));
        // (a const generic's default: no initializer, after `<` or after `,`)
        for d in ["struct S<const N: usize = 2>;\n", "struct S<T, const N: usize = 2>(T);\n"] {
            assert_eq!(skeleton(d, &[], &[]).0, d);
        }
    }

    #[test]
    fn skeleton_skips_codegen_hints_outside_macro_input() {
        let src = "#[inline(always)]\n#[cold] pub fn f() { let _ = 1; }\n#[inline] fn g() {}\n";
        let (sk, hash, _) = super::skeleton(src, &[], &[]);
        assert_eq!(sk.lines().count(), src.lines().count());
        assert!(sk.contains("pub fn f") && sk.contains("fn g") && !sk.contains('#'), "{sk}");
        assert_ne!(hash, super::skeleton(&src.replace("always", "never"), &[], &[]).1);
        let input = "wrap! { #[inline] fn f() {} }";
        assert_eq!(super::skeleton(input, &[], &[]).0, input);
    }

    #[test]
    fn prepared_interface_index_handles_pruning_and_nested_modules() {
        use super::{InterfaceSkeleton, Rmeta, chunk_starts, interface_starts, rmeta};
        use std::sync::Arc;
        let own = "fn main() {}\n";
        let a = "pub mod a {\n    pub fn first() -> i32 { 11 }\n}\n";
        let b = "pub mod b {\nmod inner {\n    pub fn add(v: i32) -> i32 { v + 1 }\n    pub fn call() { helper!(); }\n}\n}\n";
        let crates = ["a".to_string(), "b".to_string()];
        let ma = Arc::new(rmeta(a, &crates, None, &[], 0).unwrap().unwrap());
        let meta = rmeta(&format!("{a}{b}"), &crates, None, &[ma.clone()], 3).unwrap().unwrap();
        let bytes = meta.to_bytes();
        let mb = Arc::new(Rmeta::from_bytes(&bytes).unwrap());
        assert_eq!(bytes, mb.to_bytes());
        assert!(Rmeta::from_bytes(&bytes[..bytes.len() - 1]).is_none());
        assert!(Rmeta::from_bytes(&bytes[4..]).is_none());
        assert!(mb.out.values().any(|c| matches!(c.skeleton, InterfaceSkeleton::Reduced(_))));
        assert!(mb.out.values().any(|c| matches!(c.skeleton, InterfaceSkeleton::Original)));
        let mac = &mb.out.values().find(|c| matches!(c.skeleton, InterfaceSkeleton::WithoutMacros(_))).unwrap().skeleton;
        assert!(mac.cached("", &[]).is_some());
        assert!(mac.cached("", &["helper".into()]).is_none());
        assert!(matches!(InterfaceSkeleton::new("helper!();"), InterfaceSkeleton::Recompute));
        let deps = [ma, mb];
        for source in [format!("{own}{a}{b}"), format!("{own}pub mod a {{\n\n}}\n{b}"),
            format!("{own}{a}{}", b.replace("v + 1", "v + 2"))] {
            let cached = interface_starts(&source, &deps, 1).unwrap();
            assert_eq!(cached, chunk_starts(&source, &mut None).0);
        }
        assert!(interface_starts(&format!("// empty\n{a}{b}"), &deps, 1).is_none());
        assert!(interface_starts(&format!("mod open {{\n{a}{b}"), &deps, 1).is_none());
        assert!(interface_starts(&format!("{own}{}{}", a.replace("11", "22"), b.replace("add", "sub")), &deps, 1).is_none());
    }

    #[test]
    fn verify_checks_the_whole_interface_and_only_returns_the_pruned_source() {
        use super::{PrepMemo, Rmeta, prep_with_spans, rmeta};
        let dep = "pub mod dep {\n    pub struct HiddenItem;\n}\n";
        let names = ["dep".to_string()];
        let r = rmeta(dep, &names, None, &[], 0).unwrap().unwrap();
        let whole = format!("fn main() {{}}\n{dep}");
        let pruned = "fn main() {}\npub mod dep {\n\n}\n";
        let run = |r| {
            let mut memo = PrepMemo {
                rmeta: vec![std::sync::Arc::new(r)], rmeta_from: 1,
                verify_source: Some((whole.clone(), None)), ..PrepMemo::default()
            };
            prep_with_spans(pruned, &names, &mut vec![], None, &mut memo, None)
        };
        let mut bytes = r.to_bytes();
        let at = bytes.windows(10).position(|w| w == b"HiddenItem").unwrap();
        bytes[at] = b'X';
        assert!(!run(r).unwrap().contains("HiddenItem"));
        // A stale result for an item not present in the consumer must
        // still fail verification against the unpruned text.
        let err = run(Rmeta::from_bytes(&bytes).unwrap()).unwrap_err();
        assert!(err.to_string().contains("differs from the full preprocessing"), "{err}");
    }

    #[test]
    fn edits_reuse_dependency_chunks_after_item_changes() {
        use super::{PrepMemo, Rmeta, marked, prep, prep_full, rmeta};
        let dep = "pub mod dep {\npub fn value() -> u32 { fn local() -> u32 { 4 } local() }\n}\n\n";
        let r = rmeta(dep, &["dep".into()], None, &[], 0).unwrap().unwrap();
        let mut memo = PrepMemo::default();
        memo.keep_from_first();
        memo.rmeta.push(std::sync::Arc::new(Rmeta::from_bytes(&r.to_bytes()).unwrap()));
        let names = ["dep".into(), ":dep=dep".into()];
        for own in [
            "fn read() -> u32 { dep::value() }",
            "fn read() -> u32 { dep::value() + 1 }",
            "struct Added;\nfn read() -> u32 { dep::value() + 1 }",
        ] {
            let src = format!("{own}\n\n{dep}");
            memo.rmeta_from = own.lines().count() + 1;
            let mut fix = vec![];
            let text = prep(&src, &names, &mut fix, None, &mut memo).unwrap();
            let mut full_fix = vec![];
            assert_eq!(text, marked(prep_full(&src, &names, &mut full_fix, None).unwrap()));
            assert_eq!(fix, full_fix);
            assert!(memo.was_incremental(), "{own}");
        }
        // The same bytes in an open document belong to the consumer.
        memo.forget();
        memo.rmeta_from = dep.lines().count();
        prep(dep, &names, &mut vec![], None, &mut memo).unwrap();
        assert!(!memo.was_incremental());
    }

    /// A dependency crate's chunks come out the same in a dependent's source (prep_reusing, with its prepared
    /// interface) as preprocessing it whole gives, also read back from its bytes
    #[test]
    fn prepared_interface_chunks_are_the_full_preparations() {
        use super::{Rmeta, marked, prep_full, prep_reusing, rmeta};
        let a = "pub mod a { pub mod de {\npub enum U { Float(f64), Other }\nimpl U {\n    pub fn f(&self) -> u8 {\n        use self::U::*;\n        match *self {\n            Float(_) => 1,\n            Other => 2,\n        }\n    }\n}\n}\n}\n";
        let canon = format!("{a}\n");
        let r = rmeta(&canon, &["a".to_string()], None, &[], 0).unwrap().unwrap();
        assert!(!r.is_empty());
        let r = std::sync::Arc::new(Rmeta::from_bytes(&r.to_bytes()).unwrap());
        // (the dependent's own enum shares the variants)
        let own = "pub enum C { Other, Float }\nfn main() { let _ = a::de::U::Other.f(); let _ = C::Other; }\n";
        let src = format!("{own}\n{a}\n");
        let crates: Vec<String> = ["a", ":a=a"].iter().map(|x| x.to_string()).collect();
        let from = own.matches('\n').count() + 1;
        let (text, fx, made, _) = prep_reusing(&src, &crates, None, &[r], from, None).unwrap().unwrap();
        assert!(made.iter().all(|m| m.line < from), "a dependency chunk was preprocessed again");
        let mut f2 = vec![];
        assert_eq!(text, marked(prep_full(&src, &crates, &mut f2, None).unwrap()));
        assert_eq!(fx, f2);
    }

    /// With macro spans: a dependency chunk's output spans, taken from its prepared interface and told by the
    /// dependent's input spans, are those the full preparation gives (normalized), its contexts, a hoisted item's and
    /// a proc-macro location included, also read back from the interface's bytes
    #[test]
    fn prepared_interface_spans_are_the_full_preparations() {
        use super::{Rmeta, marked_with_spans, prep_full_with_spans, prep_reusing, rmeta_with_spans};
        use crate::macro_spans::MacroSpans;
        // (a hoisted item, whose piece carries the macro's context; proc-macro locations where nothing is hoisted:
        // the full preparation's locations do not follow the rename of a hoisted fn's calls)
        let hoisting = "pub mod a {\npub fn f() -> u8 {\n    fn g() -> u8 { S(1).0 }\n    g()\n}\npub struct S(pub u8);\npub fn h() -> u8 { S(2).0 }\n}\n";
        let plain = "pub mod a {\npub fn f() -> u8 { 1 }\npub struct S(pub u8);\npub fn h() -> u8 { S(2).0 }\n}\n";
        for (a, located) in [(hoisting, false), (plain, true)] {
            // (the dependency's own spans: a 2018 macro's tokens in g's and h's bodies, proc-macro locations)
            let mut sa = MacroSpans::new(2021);
            let e = sa.expansion(2018, true);
            for (at, _) in a.match_indices("S(") {
                if a[..at].ends_with("{ ") {
                    sa.replace(at, 4, 4, [(0, e.into())]);
                }
            }
            if located {
                sa.set_proc_locations(vec![(a.find("1 }").unwrap(), 2, 19), (a.find("pub struct").unwrap(), 3, 0)]);
            }
            // (its interface, as ws_rmetas makes it: from a root none of the texts has)
            let canon = format!("{a}\n");
            let mut rs = MacroSpans::new(0);
            rs.append(0, a.len(), 2021, Some(&sa));
            rs.append_proc_locations(0, a.len(), 0, &sa);
            let r = rmeta_with_spans(&canon, &["a".to_string()], None, &[], 0, Some(rs)).unwrap().unwrap();
            assert!(!r.is_empty());
            let r = std::sync::Arc::new(Rmeta::from_bytes(&r.to_bytes()).unwrap());
            let own = "fn main() { let _ = a::f() + a::h(); }\n";
            let src = format!("{own}\n{a}\n");
            let crates: Vec<String> = ["a", ":a=a"].iter().map(|x| x.to_string()).collect();
            let from = own.matches('\n').count() + 1;
            // (the dependent's: its own root, of an edition of its own or the dependency's, the dependency's text after
            // its own lines)
            for own_edition in [2021, 2024] {
                let mut joined = MacroSpans::new(own_edition);
                let start = own.len() + 1;
                joined.append(start, a.len(), 2021, Some(&sa));
                joined.append_proc_locations(start, a.len(), from as u32, &sa);
                let mut got = joined.clone();
                let (text, fx, made, _) = prep_reusing(&src, &crates, None, &[r.clone()], from, Some(&mut got)).unwrap().unwrap();
                assert!(made.iter().all(|m| m.line < from), "a dependency chunk was preprocessed again");
                let mut f2 = vec![];
                let mut want = joined.clone();
                let p = prep_full_with_spans(&src, &crates, &mut f2, None, Some(&mut want), Some(from), false).unwrap();
                assert_eq!(p.moved.is_some(), !located);
                let full = marked_with_spans(p, Some(&mut want));
                want.normalize();
                assert_eq!(text, full);
                let by_line = |f: &[(u32, u32, i32)]| {
                    let mut f = f.to_vec();
                    f.sort_by_key(|x| x.0);
                    f
                };
                assert_eq!(by_line(&fx), by_line(&f2));
                assert_eq!(got.to_text(), want.to_text());
                assert_eq!(got, want);
                assert!(want.has_macro_context());
                assert_eq!(want.has_proc_locations(), located);
            }
        }
    }

    /// chunk_range: a chunk starts at the start of a line that holds nothing but white space before the item, also
    /// on a line of several items and after a chunk that starts in the middle of a line; cutting again from any
    /// chunk start gives the chunks from there, for the repository's test programs too
    #[test]
    fn chunk_range_starts_at_blank_line_starts() {
        let src = "fn a() {}\nfn b() {} fn c() {}\n  struct D;\nmod m { fn e() {} fn f() {}\n    fn g() {}\n}\n\t\r const H: u8 = 0; static I: u8 = 0;\n";
        let (v, end) = super::chunk_range(src, 0, src.len(), vec![(0, super::FNV0)]);
        let starts: Vec<usize> = v.iter().map(|c| c.0).collect();
        let at = |t: &str| src.find(t).unwrap();
        let line_of = |t: &str| src[..at(t)].rfind('\n').map_or(0, |p| p + 1);
        assert_eq!(starts, vec![0, line_of("fn b"), line_of("struct D"), line_of("mod m"), line_of("fn g"), line_of("}\n\t"), line_of("const H")]);
        assert_eq!(end, Some(vec![(0, super::FNV0)]));
        let mut texts = vec![src.to_string(), "x".repeat(10) + &" fn k() {}".repeat(500)];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
        let mut dirs = vec![root];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") && texts.len() < 400 {
                    texts.extend(std::fs::read_to_string(&p).ok());
                }
            }
        }
        for text in &texts {
            let (v, end) = super::chunk_range(text, 0, text.len(), vec![(0, super::FNV0)]);
            for (j, c) in v.iter().enumerate() {
                let line_start = text[..c.0].rfind('\n').map_or(0, |p| p + 1);
                assert_eq!(line_start, c.0, "a chunk starts at a line start");
                let (w, e) = super::chunk_range(text, c.0, text.len(), c.2.clone());
                assert_eq!(w, v[j..], "cut again from {}", c.0);
                assert_eq!(e, end);
            }
        }
    }

    /// std_renames renames the code's paths, spaced or not, and no literal's or comment's text, with a `use` of the
    /// module or without one (`println!("fmt :: Write")` printed `fmt :: __FWr`)
    #[test]
    fn std_renames_leave_text() {
        let code = "impl core :: fmt :: Write for X {}\nfn f(_: std::sync::mpsc::Sender<u8>, _: std::sync::atomic::Ordering) {}\n";
        let want = "impl core :: fmt :: __FWr for X {}\nfn f(_: std::sync::mpsc::__Sndr<u8>, _: std::sync::atomic::__AtOrd_) {}\n";
        let text = "// fmt::Write, fmt :: Write\n/* mpsc::Sender */\nfn main() {\n    println!(\"fmt :: Write {} {}\", r#\"fmt::Write\"#, \"mpsc :: Sender\");\n    let _ = (b\"atomic::Ordering\", 'W', \"Write Sender\");\n}\n";
        for (head, head_to) in [("", ""), ("use std::fmt::Write;\nuse std::sync::mpsc::Sender;\n", "use std::fmt::__FWr;\nuse std::sync::mpsc::__Sndr;\n")] {
            let got = super::std_renames(&format!("{head}{code}{text}"));
            assert_eq!(got.as_deref(), Some(format!("{head_to}{want}{text}").as_str()), "{head:?}");
        }
        assert_eq!(super::std_renames(text), None);
    }

    /// A definition of the name is its own block's: another module's import of std's is still renamed, and a
    /// definition a macro's braces hold is the enclosing module's
    #[test]
    fn std_renames_scope_definitions() {
        let src = "mod a { pub struct Write; pub fn f(w: Write) {} }\nmod b { pub fn g() { use std::fmt::Write; struct W; impl Write for W {} } }\n";
        let want = "mod a { pub struct Write; pub fn f(w: Write) {} }\nmod b { pub fn g() { use std::fmt::__FWr; struct W; impl __FWr for W {} } }\n";
        assert_eq!(super::std_renames(src).as_deref(), Some(want));
        // (the import is the root's, the module sees it through `super::*`, and its own definition wins there)
        let src = "use std::fmt::Write;\nfn r<W: Write>(w: W) {}\nmod a { use super::*; m! { pub struct Write; } pub fn f(w: Write) {} }\n";
        let want = "use std::fmt::__FWr;\nfn r<W: __FWr>(w: W) {}\nmod a { use super::*; m! { pub struct Write; } pub fn f(w: Write) {} }\n";
        assert_eq!(super::std_renames(src).as_deref(), Some(want));
        // (a fn's own definition, under the root's import)
        let src = "use std::fmt::Write;\nfn r<W: Write>(w: W) { fn inner() { struct Write; let _ = Write; } }\n";
        let want = "use std::fmt::__FWr;\nfn r<W: __FWr>(w: W) { fn inner() { struct Write; let _ = Write; } }\n";
        assert_eq!(super::std_renames(src).as_deref(), Some(want));
    }

    /// A module's `use crate::*;` sees the crate root's imports (flume's select.rs: the root's
    /// `use std::sync::atomic::Ordering`), and the modules between it and the root are not its scope
    #[test]
    fn std_renames_through_a_crate_glob() {
        let src = "use std::sync::atomic::{AtomicBool, Ordering};\nmod a { use crate::*; pub fn f(b: &AtomicBool) { b.store(true, Ordering::SeqCst) } }\n";
        let want = "use std::sync::atomic::{AtomicBool, __AtOrd_};\nmod a { use crate::*; pub fn f(b: &AtomicBool) { b.store(true, __AtOrd_::SeqCst) } }\n";
        assert_eq!(super::std_renames(src).as_deref(), Some(want));
        let src = "use std::sync::atomic::Ordering;\nmod a { use std::cmp::Ordering; mod b { use crate::*; fn f(_: Ordering) {} } fn g(_: Ordering) {} }\n";
        let want = "use std::sync::atomic::__AtOrd_;\nmod a { use std::cmp::Ordering; mod b { use crate::*; fn f(_: __AtOrd_) {} } fn g(_: Ordering) {} }\n";
        assert_eq!(super::std_renames(src).as_deref(), Some(want));
        // (without the glob, a module does not see the root's import)
        let src = "use std::sync::atomic::Ordering;\nmod a { fn f(_: Ordering) {} }\n";
        let want = "use std::sync::atomic::__AtOrd_;\nmod a { fn f(_: Ordering) {} }\n";
        assert_eq!(super::std_renames(src).as_deref(), Some(want));
    }

    #[test]
    fn std_renames_module_aliases() {
        let head = "mod model { pub mod tree { pub struct Entry; } }\nuse crate::model::tree as btree_map;\nmod std {}\n";
        let code = "use ::std::collections::btree_map::Entry as StdEntry;\nfn f(_: btree_map::Entry) {}\n";
        let want = "use ::std::collections::btree_map::__BtE as StdEntry;\nfn f(_: btree_map::Entry) {}\n";
        assert_eq!(super::std_renames(&format!("{head}{code}")), Some(format!("{head}{want}")));
    }

    #[test]
    fn std_renames_keep_foreign_module_paths() {
        let foreign = "use tokio::sync::mpsc::Sender;\nuse ::tokio::sync::mpsc::Receiver;\nfn f(_: Sender<u8>, _: Receiver<u8>, _: tokio::sync::mpsc::Sender<u8>) {}\n";
        assert_eq!(super::std_renames(foreign), None);
        let standard = "fn g(_: ::std::sync::mpsc::Sender<u8>, _: std::sync::mpsc::Receiver<u8>) {}\n";
        let want = "fn g(_: ::std::sync::mpsc::__Sndr<u8>, _: std::sync::mpsc::__Rcvr__<u8>) {}\n";
        assert_eq!(super::std_renames(&format!("{foreign}{standard}")), Some(format!("{foreign}{want}")));
    }

    /// A workspace's library is in `pub mod name { .. }`: `crate::fmt` in it is the library's own module where the root
    /// has none (jiff's `use crate::{Error, fmt::Write};` was renamed to std's), and std's `fmt` when the library
    /// re-exports it
    #[test]
    fn std_renames_library_crate_paths() {
        let own = "pub mod jiff { pub mod fmt { pub trait Write {} pub mod buffer { use crate::{Error, fmt::Write}; fn f<W: Write>(w: W) {} } \
                   impl<W: core::fmt::Write> Write for W {} } pub struct Error; }\n";
        let want = "pub mod jiff { pub mod fmt { pub trait Write {} pub mod buffer { use crate::{Error, fmt::Write}; fn f<W: Write>(w: W) {} } \
                    impl<W: core::fmt::__FWr> Write for W {} } pub struct Error; }\n";
        assert_eq!(super::std_renames(own).as_deref(), Some(want));
        let reexport = "pub mod lib { pub use core::fmt; mod a { use crate::fmt::Write; impl Write for X {} } }\n";
        let want = "pub mod lib { pub use core::fmt; mod a { use crate::fmt::__FWr; impl __FWr for X {} } }\n";
        assert_eq!(super::std_renames(reexport).as_deref(), Some(want));
    }

    #[test]
    fn std_renames_standard_module_reexports() {
        let code = "mod format { use crate::lib::fmt::{self, Write}; impl Write for Buf {} }\n";
        let want = "mod format { use crate::lib::fmt::{self, __FWr}; impl __FWr for Buf {} }\n";
        let lib = "mod lib { pub use std::fmt::{self, Write as FmtWrite}; pub use std::io::Write; }\n";
        let lib_want = "mod lib { pub use std::fmt::{self, __FWr as FmtWrite}; pub use std::io::Write; }\n";
        assert_eq!(super::std_renames(&format!("{code}{lib}")), Some(format!("{want}{lib_want}")));
    }
}
