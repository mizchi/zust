//! Multi-file crates: replaces `mod x;` with the contents of `x.rs` (or `x/mod.rs`) to make one source,
//! and builds the map (SrcMap) from a line of the combined source → (file, line in that file).
//!
//! To keep line numbers, `mod x;` is blanked to the same length and the contents appended as `pub mod x { .. }`
//! (item order means nothing in Rust). The map takes errors' `line:col:` and panic places back to their files.

use std::path::{Path, PathBuf};

/// Line ranges of the combined source: (first line (1-based), file index, first line in that file)
#[derive(Clone, Debug, Default)]
pub struct SrcMap {
    pub segs: Vec<(u32, u32, u32)>,
    /// The file names to display (`src/main.rs`, `src/foo/bar.rs` and so on)
    pub files: Vec<String>,
    /// The files read
    pub inputs: Vec<PathBuf>,
    /// Where `mod x;` looked (`x.rs`, `x/mod.rs`, absent ones too): a file coming or going there changes the input
    pub probes: Vec<PathBuf>,
    /// Whether it depends on more than the files read (include_str!, include_bytes!): stamps cannot prove it fresh
    pub volatile: bool,
    /// The files `include!` / `include_str!` / `include_bytes!` read while loading (a workspace's no-op stamp
    /// covers them, with `inputs` and `probes`)
    pub included: Vec<PathBuf>,
    /// The files whose code `include!` put in the source, as rustc names them (the including file's directory joined
    /// with the include's path): `files[inputs.len()..]`, after the modules' files, are their display names
    pub included_code: Vec<PathBuf>,
    /// While loading: each file's `include!`s (its index in `files`, where the code they pasted is in its text), put
    /// into `segs` once every file is read (finish_includes). Empty once loaded
    pub pending_includes: Vec<(u32, crate::macros::IncludeLines)>,
    /// Where renaming a module shifted columns: (line, column, shift) (lexer::rename_module_collisions_fix)
    pub colfix: Vec<(u32, u32, i32)>,
    /// Edition provenance relative to the workspace's expanded source text.
    pub macro_spans: Option<crate::macro_spans::MacroSpans>,
    /// The root file's `extern crate x;` items, which the configuring blanks: (byte offset, text)
    /// (cfg::strip_noting). Kept for single-file checks and workspace roots
    pub externs: Vec<(usize, String)>,
    /// The root file's `extern crate` items outside any block: (alias, name). As in rustc's extern
    /// prelude, every module of the crate sees the alias (`extern crate serde_core as serde;`, then `use serde::de;`
    /// in a module's file)
    pub crate_aliases: Vec<(String, String)>,
    /// Whether the loading keeps `externs`
    pub keep_externs: bool,
    /// The root file's first `cfg` predicate rustc cannot read (cfg::malformed_cfg), found before the configuring
    /// takes the attributes away; kept with `externs`
    pub cfg_err: Option<String>,
    /// While loading (load_crate_overlay): texts read in place of the files' (an editor's unsaved documents), as
    /// (file_key of the path, text). Empty once loaded
    pub overlay: Vec<(String, String)>,
    /// During workspace loading, defer parsing disabled items until after the build fingerprint.
    pub defer_disabled_syntax: bool,
    pub disabled_items: Vec<DisabledItems>,
}

#[derive(Clone, Debug)]
pub struct DisabledItems {
    src: String,
    file: String,
    spans: Vec<(usize, usize)>,
}

impl DisabledItems {
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.spans.iter().map(|&(start, end)| &self.src[start..end])
    }

    pub fn error(&self) -> Option<String> {
        self.spans.iter().find_map(|&(start, end)| crate::cfg::disabled_item_error(&self.src, start, end))
            .map(|e| format!("{}:{e}", self.file))
    }
}

/// The bytes of a loaded crate's text and map (SrcMap::encode): varint lengths, counts and numbers
struct Enc<'a>(&'a mut Vec<u8>);

impl Enc<'_> {
    fn n(&mut self, v: usize) {
        crate::enc::put_varint(self.0, v as u64);
    }
    fn s(&mut self, s: &str) {
        self.n(s.len());
        self.0.extend_from_slice(s.as_bytes());
    }
    fn p(&mut self, p: &Path) {
        self.s(p.to_str().unwrap_or_default());
    }
}

struct Dec<'a>(crate::enc::Rd<'a>);

impl<'a> Dec<'a> {
    fn n(&mut self) -> Option<usize> {
        usize::try_from(self.0.varint()?).ok()
    }
    fn s(&mut self) -> Option<&'a str> {
        let n = self.n()?;
        std::str::from_utf8(self.0.take(n)?).ok()
    }
    fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.n()?;
        // (a count past what is left is no list: each element takes at least one byte)
        if n > self.0.d.len() - self.0.pos {
            return None;
        }
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(f(self)?);
        }
        Some(v)
    }
}

impl SrcMap {
    /// A loaded crate's text and map as bytes, for a workspace build's cache of its loading (decode reads them back).
    /// None for a map that holds what is not kept: macro spans (not made by loading), an editor's texts, a path that
    /// is not UTF-8
    pub fn encode(&self, text: &str) -> Option<Vec<u8>> {
        if self.macro_spans.is_some() || !self.overlay.is_empty() || !self.pending_includes.is_empty() {
            return None;
        }
        let paths = self.inputs.iter().chain(&self.probes).chain(&self.included).chain(&self.included_code);
        if paths.clone().any(|p| p.to_str().is_none()) {
            return None;
        }
        let mut out = Vec::with_capacity(text.len() + 4096);
        let mut e = Enc(&mut out);
        e.s(text);
        e.n(self.segs.len());
        for &(a, b, c) in &self.segs {
            for v in [a, b, c] {
                e.n(v as usize);
            }
        }
        for list in [&self.files] {
            e.n(list.len());
            for s in list {
                e.s(s);
            }
        }
        for list in [&self.inputs, &self.probes, &self.included, &self.included_code] {
            e.n(list.len());
            for p in list {
                e.p(p);
            }
        }
        e.n(self.colfix.len());
        for &(l, c, d) in &self.colfix {
            e.n(l as usize);
            e.n(c as usize);
            e.n(d as u32 as usize);
        }
        e.n(self.externs.len());
        for (at, s) in &self.externs {
            e.n(*at);
            e.s(s);
        }
        e.n(self.crate_aliases.len());
        for (a, b) in &self.crate_aliases {
            e.s(a);
            e.s(b);
        }
        match &self.cfg_err {
            Some(s) => {
                e.n(1);
                e.s(s);
            }
            None => e.n(0),
        }
        e.n(self.disabled_items.len());
        for d in &self.disabled_items {
            e.s(&d.src);
            e.s(&d.file);
            e.n(d.spans.len());
            for &(a, b) in &d.spans {
                e.n(a);
                e.n(b);
            }
        }
        let flags = self.volatile as usize | (self.keep_externs as usize) << 1 | (self.defer_disabled_syntax as usize) << 2;
        e.n(flags);
        Some(out)
    }

    /// What encode wrote: (text, map), or None if the bytes are not such
    pub fn decode(b: &[u8]) -> Option<(String, SrcMap)> {
        let (text, map) = SrcMap::decode_in(b)?;
        Some((std::str::from_utf8(&b[text]).ok()?.to_string(), map))
    }

    /// As decode, with the text left where it is in `b`: its range, not checked to be UTF-8 (a caller that makes a
    /// String of it in place checks it then, once)
    pub fn decode_in(b: &[u8]) -> Option<(std::ops::Range<usize>, SrcMap)> {
        let mut d = Dec(crate::enc::Rd::new(b));
        let n = d.n()?;
        let start = d.0.pos;
        d.0.take(n)?;
        let text = start..start + n;
        let segs = d.list(|d| Some((d.n()? as u32, d.n()? as u32, d.n()? as u32)))?;
        let files = d.list(|d| d.s().map(str::to_string))?;
        let path = |d: &mut Dec| d.s().map(PathBuf::from);
        let inputs = d.list(path)?;
        let probes = d.list(path)?;
        let included = d.list(path)?;
        let included_code = d.list(path)?;
        let colfix = d.list(|d| Some((d.n()? as u32, d.n()? as u32, d.n()? as u32 as i32)))?;
        let externs = d.list(|d| Some((d.n()?, d.s()?.to_string())))?;
        let crate_aliases = d.list(|d| Some((d.s()?.to_string(), d.s()?.to_string())))?;
        let cfg_err = match d.n()? {
            0 => None,
            1 => Some(d.s()?.to_string()),
            _ => return None,
        };
        let disabled_items = d.list(|d| {
            let (src, file) = (d.s()?.to_string(), d.s()?.to_string());
            let spans = d.list(|d| Some((d.n()?, d.n()?)))?;
            // (each span is in its file's text)
            spans.iter().all(|&(a, e)| a <= e && src.is_char_boundary(a) && src.is_char_boundary(e) && e <= src.len())
                .then_some(DisabledItems { src, file, spans })
        })?;
        let flags = d.n()?;
        if d.0.pos != b.len() || flags > 7 {
            return None;
        }
        let map = SrcMap {
            segs, files, inputs, probes, volatile: flags & 1 != 0, included, included_code, pending_includes: vec![], colfix, macro_spans: None, externs, crate_aliases,
            keep_externs: flags & 2 != 0, cfg_err, overlay: vec![], defer_disabled_syntax: flags & 4 != 0, disabled_items,
        };
        Some((text, map))
    }

    /// A single file (one range)
    pub fn single(name: &str) -> SrcMap {
        SrcMap { segs: vec![(1, 0, 1)], files: vec![name.to_string()], inputs: vec![], probes: vec![], volatile: false, colfix: vec![], externs: vec![], keep_externs: false, cfg_err: None, ..SrcMap::default() }
    }

    pub fn source_files(&self, standalone: bool) -> Vec<(u32, String)> {
        self.segs.iter().filter_map(|&(line, file, _)| {
            let file = file as usize;
            let path = if standalone {
                self.path_of(file).map(|path| path.to_string_lossy().into_owned())
            } else {
                None
            };
            Some((line, match path { Some(path) => path, None => self.files.get(file)?.clone() }))
        }).collect()
    }

    /// The path of `files[file]`: a module's file, or one whose code `include!` put in
    pub fn path_of(&self, file: usize) -> Option<&Path> {
        match file.checked_sub(self.inputs.len()) {
            None => self.inputs.get(file),
            Some(k) => self.included_code.get(k),
        }
        .map(PathBuf::as_path)
    }

    /// Each range of `segs` as (first line of the combined source, its first line in its file) (cfg::source_lines)
    pub fn source_lines(&self) -> Vec<(u32, u32)> {
        self.segs.iter().map(|&(line, _, original)| (line, original)).collect()
    }

    /// The ranges of the files that `include!`d code split where the code is, which names its file (appended to
    /// `files`, after the modules' files). Only with includes
    fn finish_includes(&mut self) {
        let pending = std::mem::take(&mut self.pending_includes);
        if pending.is_empty() {
            return;
        }
        // (each one's files: 0 the including file, k its lines.files[k - 1], by their index in `files`)
        let mut index: Vec<Vec<u32>> = Vec::with_capacity(pending.len());
        for (file, lines) in &pending {
            let dir = self.inputs[*file as usize].parent().unwrap_or(Path::new(".")).to_path_buf();
            let mut ix = vec![*file];
            for rel in &lines.files {
                ix.push(self.files.len() as u32);
                self.files.push(included_display(&self.files[*file as usize], rel));
                self.included_code.push(dir.join(rel));
            }
            index.push(ix);
        }
        let mut segs = Vec::with_capacity(self.segs.len() + pending.iter().map(|p| p.1.segs.len()).sum::<usize>());
        for (k, &(start, file, first)) in self.segs.iter().enumerate() {
            let Some(p) = pending.iter().position(|p| p.0 == file) else {
                segs.push((start, file, first));
                continue;
            };
            let (lines, ix) = (&pending[p].1, &index[p]);
            // (the range: from line `first` of the file's text, up to where the next range starts)
            let len = self.segs.get(k + 1).map(|next| next.0.saturating_sub(start));
            let (f, l) = lines.locate(first);
            segs.push((start, ix[f as usize], l));
            for &(at, f, l) in &lines.segs[lines.segs.partition_point(|s| s.0 <= first)..] {
                if len.is_some_and(|len| at >= first + len) {
                    break;
                }
                segs.push((start + (at - first), ix[f as usize], l));
            }
        }
        self.segs = segs;
    }

    /// A loading error at `file:line:` of a file's text with the code `include!` put in it (`mod x;` with no file):
    /// at the file and line there
    fn include_error(&self, e: String) -> String {
        for (file, lines) in &self.pending_includes {
            let display = &self.files[*file as usize];
            let Some(rest) = e.strip_prefix(display.as_str()).and_then(|rest| rest.strip_prefix(':')) else { continue };
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            let Ok(line) = rest[..digits].parse() else { continue };
            let (k, line) = lines.locate(line);
            let name = match k {
                0 => display.clone(),
                k => included_display(display, &lines.files[k as usize - 1]),
            };
            return format!("{name}:{line}{}", &rest[digits..]);
        }
        e
    }

    /// A line of the combined source → (file name, line in the file)
    pub fn locate(&self, line: u32) -> (&str, u32) {
        let mut best = (0u32, 1u32, 1u32);
        for &(s, f, first) in &self.segs {
            if s <= line {
                best = (f, s, first);
            }
        }
        let name = self.files.get(best.0 as usize).map(|s| s.as_str()).unwrap_or("src/main.rs");
        (name, line - best.1 + best.2)
    }

    /// A line of the combined source in code an `include!` of the root file put in, nested ones too → (the line of
    /// that call in the root file, the included file, the line there). The root's range after the code starts at the
    /// call's line (what follows the call: expand_include_code). None in other code, and in code a module's file includes
    pub fn include_call(&self, line: u32) -> Option<(u32, &str, u32)> {
        let included = self.files.len().checked_sub(self.included_code.len())? as u32;
        let k = self.segs.iter().rposition(|s| s.0 <= line)?;
        let (start, file, first) = self.segs[k];
        if file < included {
            return None;
        }
        let after = self.segs[k + 1..].iter().find(|s| s.1 < included)?;
        (after.1 == 0).then(|| (after.2, self.files[file as usize].as_str(), first + (line - start)))
    }

    /// A line of the root file → the line of the combined source (locate's inverse for the root file)
    pub fn root_to_combined(&self, line: u32) -> u32 {
        let mut best = None;
        for &(s, f, first) in &self.segs {
            if f == 0 && first <= line {
                best = Some((s, first));
            }
        }
        best.map_or(line, |(s, first)| s + (line - first))
    }

    /// Maps the column of a (line, column) in the combined source back to the column before renaming
    pub fn fix_col(&self, line: u32, col: u32) -> u32 {
        let mut d = 0;
        for &(l, c, cum) in &self.colfix {
            if l == line && c <= col {
                d = cum;
            }
        }
        (col as i64 - d as i64).max(0) as u32
    }

    /// relocate_err, and a second place `(at L:C)` in the message: `(at L:C)` in the same file, else `(at file:L:C)`
    pub fn relocate_err(&self, e: &str) -> String {
        self.relocate_diagnostic(e, None)
    }

    /// Relocate a compiler diagnostic from the workspace's expanded source text.
    pub fn relocate_expanded_err(&self, e: &str, source: &str) -> String {
        self.relocate_diagnostic(e, Some(source))
    }

    fn diagnostic_position(&self, line: u32, col: u32, source: Option<&str>) -> (&str, u32, u32) {
        let col = self.fix_col(line, col);
        if let Some(spans) = self.macro_spans.as_ref().filter(|spans| spans.has_proc_locations())
            && let Some(source) = source
            && let (Some(row), Some(column)) = (line.checked_sub(1), col.checked_sub(1))
            && let Some(text) = source.split('\n').nth(row as usize)
            && let Some((byte, _)) = text.char_indices().nth(column as usize)
            && let Some((original_line, original_col)) = spans.proc_location(text.as_ptr() as usize - source.as_ptr() as usize + byte)
        {
            let (file, line) = self.locate(original_line);
            return (file, line, original_col + 1);
        }
        let (file, line) = self.locate(line);
        (file, line, col)
    }

    fn relocate_diagnostic(&self, e: &str, source: Option<&str>) -> String {
        let head = self.relocate_head(e, source);
        let Some(k) = head.find("(at ") else { return head };
        let rest = &head[k + 4..];
        let b = rest.as_bytes();
        let mut i = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if i == 0 || i >= b.len() || b[i] != b':' || j == i + 1 || j >= b.len() || b[j] != b')' {
            return head;
        }
        let line: u32 = rest[..i].parse().unwrap_or(0);
        let col: u32 = rest[i + 1..j].parse().unwrap_or(0);
        let (f, l, c) = self.diagnostic_position(line, col, source);
        let main_file = head.split(':').next().unwrap_or("");
        let place = if f == main_file { format!("{l}:{c}") } else { format!("{f}:{l}:{c}") };
        format!("{}(at {place}){}", &head[..k], &rest[j + 1..])
    }

    /// Turns the leading `line:col:` (or `line:`) of an error into `file:line:col:`
    fn relocate_head(&self, e: &str, source: Option<&str>) -> String {
        let b = e.as_bytes();
        let mut i = 0;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == 0 || i >= b.len() || b[i] != b':' {
            return e.to_string();
        }
        let line: u32 = e[..i].parse().unwrap_or(0);
        // (column)
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > i + 1 && j < b.len() && b[j] == b':' {
            let col: u32 = e[i + 1..j].parse().unwrap_or(0);
            let (f, l, c) = self.diagnostic_position(line, col, source);
            return format!("{f}:{l}:{c}{}", &e[j..]);
        }
        let (f, l) = self.locate(line);
        format!("{f}:{l}{}", &e[i..])
    }
}

/// The name to display of a file the code of `include!(rel)` in the file named `including` is from: beside it, as a
/// module's file is named
fn included_display(including: &str, rel: &Path) -> String {
    let rel = rel.to_string_lossy();
    match including.rsplit_once('/') {
        _ if Path::new(rel.as_ref()).is_absolute() => rel.into_owned(),
        Some((dir, _)) => join_disp(dir, &rel),
        None => rel.into_owned(),
    }
}

fn line_count(s: &str) -> u32 {
    crate::lexer::count_newlines(s.as_bytes()) as u32
}

/// line_count of a text that grows (a prefix of it longer each time), counting what was added since the last call
/// (`seen`: the length and the lines counted)
fn lines_so_far(text: &str, seen: &mut (usize, u32)) -> u32 {
    if text.len() < seen.0 {
        *seen = (0, 0);
    }
    seen.1 += line_count(&text[seen.0..]);
    seen.0 = text.len();
    seen.1
}

/// Reads the crate root file (main.rs / lib.rs), expanding `mod x;`; display names the root (as `src/main.rs`)
pub fn load_crate(root: &Path, display: &str, cfg: &crate::cfg::CfgSet) -> Result<(String, SrcMap), String> {
    load_crate_in(root, display, cfg, None, SrcMap::default())
}

/// The `extern crate` items among `externs` (byte ranges of `src`) that stand outside any block:
/// (alias, name). `self`, the standard crates and `as _` do not introduce a dependency binding.
pub fn crate_aliases(src: &str, externs: &[(usize, usize)]) -> Vec<(String, String)> {
    let mut out = vec![];
    for &(a, b) in externs {
        let code = &src[a..b];
        let toks = crate::lexer::tokenize(code.as_bytes());
        let Some((name, alias, _)) = crate::cfg::extern_crate_names(code.as_bytes(), &toks, 0) else { continue };
        let spelled = |i: usize| &code[toks[i].1..toks[i].2];
        let (name, alias) = (spelled(name), spelled(alias.unwrap_or(name)));
        if alias == "_" || matches!(name, "self" | "std" | "core" | "alloc") {
            continue;
        }
        let before = crate::lexer::tokenize(src[..a].as_bytes());
        let depth = before.iter().fold(0i32, |d, &(k, s, _)| match (k, src.as_bytes()[s]) {
            (1, b'{') => d + 1,
            (1, b'}') => d - 1,
            _ => d,
        });
        if depth == 0 {
            out.push((alias.to_string(), name.to_string()));
        }
    }
    out
}

/// [`load_crate`], keeping the root file's `extern crate` items that the configuring blanks (SrcMap::externs): for
/// `zustc check`, which reads the names they define
pub fn load_crate_keeping_externs(root: &Path, display: &str, cfg: &crate::cfg::CfgSet) -> Result<(String, SrcMap), String> {
    load_crate_in(root, display, cfg, None, SrcMap { keep_externs: true, ..SrcMap::default() })
}

/// Load the same bytes that a standalone check has already read for
/// content validation. Modules and includes still come from disk.
pub fn load_check_source(root: &Path, display: &str, cfg: &crate::cfg::CfgSet, source: String) -> Result<(String, SrcMap), String> {
    load_crate_in(root, display, cfg, Some(source), SrcMap { keep_externs: true, ..SrcMap::default() })
}

/// Loads workspace source, reading overlay text in place of the corresponding file on disk.
/// A file only in the overlay is not looked for: `mod x;` finds files on disk.
/// The caller validates disabled item syntax when the workspace fingerprint changes.
pub fn load_crate_overlay(root: &Path, display: &str, cfg: &crate::cfg::CfgSet, overlay: &[(PathBuf, String)]) -> Result<(String, SrcMap), String> {
    let overlay = overlay.iter().map(|(p, t)| (file_key(p), t.clone())).collect();
    let (text, mut map) = load_crate_in(root, display, cfg, None, SrcMap { overlay, defer_disabled_syntax: true, ..SrcMap::default() })?;
    map.overlay = vec![];
    Ok((text, map))
}

fn load_crate_in(root: &Path, display: &str, cfg: &crate::cfg::CfgSet, source: Option<String>, mut map: SrcMap) -> Result<(String, SrcMap), String> {
    let dir = root.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let disp_dir = match display.rfind('/') {
        Some(i) => display[..i].to_string(),
        None => String::new(),
    };
    let mut open = vec![];
    let text = load_file(root, display, dir.as_path(), &disp_dir, 1, &mut map, cfg, &mut open, source).map_err(|e| map.include_error(e))?;
    map.finish_includes();
    Ok((text, map))
}

unsafe extern "C" {
    #[link_name = "realpath"]
    fn c_realpath(path: *const u8, resolved: *mut u8) -> *mut u8;
    #[link_name = "free"]
    fn c_free(p: *mut u8);
}

/// Which file a path names, to find circular modules: the path with symbolic links resolved (libc realpath: this
/// file is also compiled by zustc, whose std has no canonicalize). `link/../a.rs` is a.rs beside where link
/// points, not beside link. When realpath fails, the path with `.` and `x/..` taken out as text
fn file_key(p: &Path) -> String {
    let c = format!("{}\0", p.display());
    // SAFETY: c ends with NUL; with a null buffer realpath returns a malloc'd NUL-terminated string (or null)
    let r = unsafe { c_realpath(c.as_bytes().as_ptr(), std::ptr::null_mut()) };
    if r.is_null() {
        return lexical(p);
    }
    let mut out: Vec<u8> = vec![];
    let mut i = 0;
    // SAFETY: r is NUL-terminated
    while unsafe { *r.add(i) } != 0 {
        out.push(unsafe { *r.add(i) });
        i += 1;
    }
    unsafe { c_free(r) };
    String::from_utf8_lossy(&out).into_owned()
}

/// The path with `.` and `x/..` taken out (as text: two spellings of one file compare equal)
fn lexical(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    let abs = s.starts_with('/');
    let mut parts: Vec<&str> = vec![];
    for c in s.split('/') {
        if c.is_empty() || c == "." {
            continue;
        }
        if c == ".." && parts.last().is_some_and(|l| *l != "..") {
            parts.pop();
            continue;
        }
        parts.push(c);
    }
    let j = parts.join("/");
    if abs { format!("/{j}") } else { j }
}

/// Reads and expands file path; mod_dir holds child module files; start is its first line in the combined source.
/// open: the files being read (from the root); the same file again is a cycle ("circular modules", as in rustc)
#[allow(clippy::too_many_arguments)]
fn load_file(path: &Path, display: &str, mod_dir: &Path, disp_dir: &str, start: u32, map: &mut SrcMap, cfg: &crate::cfg::CfgSet, open: &mut Vec<(String, String)>, source: Option<String>) -> Result<String, String> {
    let key = file_key(path);
    if let Some(i) = open.iter().position(|o| o.0 == key) {
        let chain: Vec<&str> = open[i..].iter().chain(std::iter::once(&open[i])).map(|o| o.1.as_str()).collect();
        return Err(format!("{}: circular modules: {}", open[open.len() - 1].1, chain.join(" -> ")));
    }
    // (spellings the text does not catch, such as symbolic links, still stop)
    if open.len() >= 256 {
        return Err(format!("{display}: modules nested more than 256 deep"));
    }
    open.push((key, display.to_string()));
    let r = load_file_in(path, display, mod_dir, disp_dir, start, map, cfg, open, source);
    open.pop();
    r
}

/// src with its `env!` / `option_env!` expanded (not inlined: load_file_in's loop over every file stays as it was)
#[inline(never)]
fn env_values(src: String, cfg: &crate::cfg::CfgSet) -> String {
    crate::macros::expand_env(&src, cfg).unwrap_or(src)
}

#[allow(clippy::too_many_arguments)]
fn load_file_in(path: &Path, display: &str, mod_dir: &Path, disp_dir: &str, start: u32, map: &mut SrcMap, cfg: &crate::cfg::CfgSet, open: &mut Vec<(String, String)>, source: Option<String>) -> Result<String, String> {
    let src = if let Some(source) = source {
        source
    } else {
        let key = if map.overlay.is_empty() { String::new() } else { file_key(path) };
        match map.overlay.iter().find(|o| o.0 == key) {
            Some(o) => o.1.clone(),
            None => std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?,
        }
    };
    if let Some(error) = crate::lexer::raw_string_delimiter_error(&src, cfg.edition) {
        return Err(format!("{display}:{error}"));
    }
    // (edition 2021's reserved prefixes, before any macro takes the tokens as its input: `m!(foo#bar)`)
    let mut attrs = cfg.edition < 2021;
    if cfg.edition >= 2021 {
        if let Some(e) = crate::lexer::unknown_prefix_noting_attrs(&src, &mut attrs) {
            return Err(format!("{display}:{e}"));
        }
    }
    // (a doc comment the file ends in, as written: a module's file is a list of items too)
    if let Some(e) = crate::lexer::doc_at_end(&src) {
        return Err(format!("{display}:{e}"));
    }
    // (cfg is evaluated first: the file of a false `#[cfg(..)] mod x;` is not read)
    // (and whether it may call `env!` / `option_env!`, seen by the same tokens)
    let directives = attrs || src.contains("!");
    let mut env = (!directives).then_some(false);
    let mut externs = vec![];
    let mut cfg_error = None;
    let mut disabled_spans = vec![];
    let stripped = if !directives {
        crate::cfg::strip_extern_crates(&src, cfg, &mut externs)
    } else if map.defer_disabled_syntax {
        crate::cfg::strip_recording_disabled(&src, cfg, &mut env, &mut externs, &mut disabled_spans)
    } else {
        crate::cfg::strip_validating(&src, cfg, &mut env, &mut externs, &mut cfg_error)
    };
    if map.inputs.is_empty() && map.keep_externs {
        map.cfg_err = crate::cfg::pre_cfg_syntax(&src).or_else(|| {
            if directives { crate::cfg::malformed_cfg(&src, stripped.as_deref(), cfg) } else { None }
        }).or(cfg_error);
    } else if let Some(e) = cfg_error.or_else(|| {
        (directives && map.defer_disabled_syntax && memchr::memmem::find(src.as_bytes(), b"cfg_attr").is_some())
            .then(|| crate::cfg::malformed_cfg(&src, stripped.as_deref(), cfg)).flatten()
    }) {
        return Err(format!("{display}:{e}"));
    }
    if map.inputs.is_empty() {
        map.crate_aliases = crate_aliases(&src, &externs);
    }
    let src = match stripped {
        Some(t) => {
            // (the root file's `extern crate` items, for a caller that asked)
            if map.inputs.is_empty() && (map.keep_externs || map.defer_disabled_syntax) {
                map.externs = externs.iter().map(|&(a, b)| (a, src[a..b].to_string())).collect();
            }
            if !disabled_spans.is_empty() {
                map.disabled_items.push(DisabledItems { src, file: display.to_string(), spans: disabled_spans });
            }
            t
        }
        None => src,
    };
    // (the file as written, its cfgs evaluated, before any macro: a `mod x;` not in it came from a macro's body
    // (written_mod). Kept as it is; what `env!` / `include!` change is a text of its own, so no file is copied)
    let raw = src;
    map.inputs.push(path.to_path_buf());
    // (the configured root, while its `extern crate` items are kept: the expansions below may move what follows)
    let configured = if map.inputs.len() == 1 && !map.externs.is_empty() { Some(raw.clone()) } else { None };
    // (`env!` / `option_env!` read the environment, which file stamps do not cover. A workspace's no-op build reads
    // every file: one more look at the source only when the cfg pass did not read its tokens)
    let mut changed = if directives { crate::macros::expand_input_arguments(&raw, cfg) } else { None };
    if env.unwrap_or_else(|| crate::macros::may_use_env(&raw)) {
        map.volatile = true;
        if let Some(expanded) = crate::macros::expand_env(changed.as_deref().unwrap_or(&raw), cfg) {
            changed = Some(expanded);
        }
    }
    // (an included file in the overlay is read from it, as a module's file is)
    let included = std::cell::RefCell::new(Vec::new());
    let read = |p: &Path| -> std::io::Result<Vec<u8>> {
        included.borrow_mut().push(p.to_path_buf());
        if !map.overlay.is_empty() {
            let k = file_key(p);
            if let Some(o) = map.overlay.iter().find(|o| o.0 == k) {
                return Ok(o.1.clone().into_bytes());
            }
        }
        std::fs::read(p)
    };
    let mut include_lines = crate::macros::IncludeLines::default();
    let inc = if directives {
        crate::macros::expand_includes_with(changed.as_deref().unwrap_or(&raw), path.parent().unwrap_or(Path::new(".")), &read, &mut include_lines)
    } else { Ok(None) };
    map.included.extend(included.into_inner());
    match inc {
        Ok(Some(s)) => {
            map.volatile = true;
            // (and the `env!` of what `include!` put in: before it, `env!` gave the include's path)
            changed = Some(if crate::macros::may_use_env(&s) { env_values(s, cfg) } else { s });
        }
        Ok(None) => {}
        Err(e) => {
            if let Some((line, detail)) = e.split_once(':') && let Ok(line) = line.parse() {
                let (file, line) = include_lines.locate(line);
                let owner = if file == 0 { display.to_string() } else {
                    included_display(display, &include_lines.files[file as usize - 1])
                };
                return Err(format!("{owner}:{line}:{detail}"));
            }
            return Err(format!("{display}: {e}"));
        }
    }
    if directives && let Some(expanded) = crate::macros::expand_file_module_calls(changed.as_deref().unwrap_or(&raw), cfg) {
        changed = Some(expanded);
    }
    let module_calls = if directives { module_calls(changed.as_deref().unwrap_or(&raw), cfg) } else { None }.unwrap_or_default();
    if let Some(source) = module_calls.source {
        changed = Some(source);
    }
    let src: &str = changed.as_deref().unwrap_or(&raw);
    // (the root's `extern crate` items keep their places before the first byte an expansion changed)
    if let Some(c) = configured {
        let same = c.bytes().zip(src.bytes()).take_while(|(a, b)| a == b).count();
        map.externs.retain(|(p, x)| p + x.len() <= same);
    }
    let fi = map.files.len() as u32;
    map.files.push(display.to_string());
    map.segs.push((start, fi, 1));
    // (the lines of this file below are those of its text with the code `include!` put in it: finish_includes
    // takes them to the files')
    if !include_lines.segs.is_empty() {
        map.pending_includes.push((fi, include_lines));
    }
    // Without a module declaration, neither blanking nor hoisting
    // can change the file. Keep the loader's allocation in this case.
    if memchr::memmem::find(src.as_bytes(), b"mod").is_none() {
        return Ok(changed.unwrap_or(raw));
    }
    let (blanked, kids) = blank_mod_decls(src, cfg, &module_calls.calls).map_err(|e| {
        if e.split_once(':').is_some_and(|(line, _)| line.parse::<u32>().is_ok()) {
            format!("{display}:{e}")
        } else {
            format!("{display}: {e}")
        }
    })?;
    let mut kids = kids;
    if !module_calls.modules.is_empty() {
        kids.extend(module_calls.modules);
        kids.sort_by_key(|kid| kid.declaration);
    }
    let end_line = 1 + line_count(&src);
    if kids.is_empty() {
        return hoist_macro_mods(blanked, path, mod_dir, disp_dir, start, map, cfg, open, fi, end_line);
    }
    // (a `mod x;` inside inline modules: its file goes in that place, `pub mod x { .. }` on lines of its own; the
    // rest of the line continues on the line of the closing brace)
    let mut text = String::new();
    let mut seen = (0, 0);
    let mut blanked_seen = (0, 0);
    let mut last = 0;
    let mut top = vec![];
    // Attach only the immediate child's read error to its declaration. An
    // error inside that file already names its own source and position.
    let at_declaration = |declaration: usize, msg: &str| {
        let before = &src[..declaration];
        let line = 1 + line_count(before);
        let col = 1 + before.rsplit('\n').next().unwrap_or_default().chars().count();
        format!("{display}:{line}:{col}: {msg}")
    };
    let at_mod = |error: String, child: &Path, declaration: usize| {
        if let Some(msg) = error.strip_prefix(display).and_then(|s| s.strip_prefix(": ")).filter(|s| s.starts_with("circular modules:")) {
            return at_declaration(declaration, msg);
        }
        let file = child.display().to_string();
        let Some(detail) = error.strip_prefix(&file).and_then(|rest| rest.strip_prefix(": ")) else { return error };
        at_declaration(declaration, &format!("couldn't find file `{file}`: {detail}"))
    };
    let ambiguous = |name: &str, a: &Path, b: &Path, declaration| {
        at_declaration(declaration, &format!("file for module `{name}` found at both {:?} and {:?} (E0761)", a, b))
    };
    for ModuleFile { declaration, name, path_attr, nested, private, import_macros } in kids {
        let vis = if private { "pub(self)" } else { "pub" };
        let Some((pos, parts)) = nested else {
            top.push((name, path_attr, private, declaration));
            continue;
        };
        text.push_str(&blanked[last..pos]);
        last = pos;
        let file_line = 1 + lines_so_far(&blanked[..pos], &mut blanked_seen);
        let mut dir = mod_dir.to_path_buf();
        let mut ddisp = disp_dir.to_string();
        for p in &parts {
            let d = match p {
                Ok(n) | Err(n) => n,
            };
            dir = dir.join(d);
            ddisp = join_disp(&ddisp, d);
        }
        let (p, disp, sub, sub_disp) = match path_attr {
            // (`#[macro_use] #[path = "x.rs"] mod m;` outside inline modules: beside this file, as a top-level one)
            Some(pa) if parts.is_empty() => {
                let p = path.parent().unwrap_or(Path::new(".")).join(&pa);
                map.probes.push(p.clone());
                let sub = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
                (p, join_disp(disp_dir, &pa), sub, disp_dir.to_string())
            }
            Some(pa) => {
                let p = dir.join(&pa);
                let sub = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
                (p, join_disp(&ddisp, &pa), sub, ddisp.clone())
            }
            None => {
                let a = dir.join(format!("{}.rs", fs_name(&name)));
                let b = dir.join(fs_name(&name)).join("mod.rs");
                map.probes.push(a.clone());
                map.probes.push(b.clone());
                // (a `mod x;` a macro body declares (serde_core's `crate_root!` in crate_root.rs, called in lib.rs): rustc
                // looks beside the file that calls it; beside this file is that for a macro called from its parent)
                let here = path.parent().unwrap_or(Path::new(".")).to_path_buf();
                let mut hdir = here.clone();
                for p in &parts {
                    hdir = hdir.join(match p {
                        Ok(n) | Err(n) => n,
                    });
                }
                let (c, d) = (hdir.join(format!("{}.rs", fs_name(&name))), hdir.join(fs_name(&name)).join("mod.rs"));
                if a.is_file() && b.is_file() {
                    return Err(ambiguous(&name, &a, &b, declaration));
                }
                if a.exists() {
                    (a, join_disp(&ddisp, &format!("{}.rs", fs_name(&name))), dir.join(fs_name(&name)), join_disp(&ddisp, fs_name(&name)))
                } else if b.exists() {
                    (b, join_disp(&ddisp, &format!("{}/mod.rs", fs_name(&name))), dir.join(fs_name(&name)), join_disp(&ddisp, fs_name(&name)))
                } else if hdir != dir && !written_mod(&raw, &name) && (c.exists() || d.exists()) {
                    map.probes.push(c.clone());
                    map.probes.push(d.clone());
                    let pdisp = match display.rsplit_once('/') {
                        Some((dd, _)) => dd.to_string(),
                        None => String::new(),
                    };
                    if c.exists() {
                        (c, join_disp(&pdisp, &format!("{}.rs", fs_name(&name))), hdir.join(fs_name(&name)), join_disp(&pdisp, fs_name(&name)))
                    } else {
                        (d, join_disp(&pdisp, &format!("{}/mod.rs", fs_name(&name))), hdir.join(fs_name(&name)), join_disp(&pdisp, fs_name(&name)))
                    }
                } else {
                    return Err(mod_not_found(display, &src, &name));
                }
            }
        };
        let attribute = if import_macros { "#[macro_use] " } else { "" };
        text.push_str(&format!("\n{attribute}{vis} mod {name} {{\n"));
        let at = start + lines_so_far(&text, &mut seen);
        let body = load_file(p.as_path(), &disp, sub.as_path(), &sub_disp, at, map, cfg, open, None)
            .map_err(|e| at_mod(e, &p, declaration))?;
        text.push_str(&body);
        text.push_str("\n}");
        map.segs.push((start + lines_so_far(&text, &mut seen), fi, file_line));
    }
    text.push_str(&blanked[last..]);
    if top.is_empty() {
        return hoist_macro_mods(text, path, mod_dir, disp_dir, start, map, cfg, open, fi, end_line);
    }
    text.push('\n');
    for (name, path_attr, private, declaration) in top {
        let vis = if private { "pub(self)" } else { "pub" };
        // (`#[path = "x.rs"] mod m;`: that file, beside this one; its own modules are beside it too)
        if let Some(pa) = path_attr {
            let here = path.parent().unwrap_or(Path::new("."));
            let p = here.join(pa.as_str());
            map.probes.push(p.clone());
            let disp = join_disp(disp_dir, &pa);
            let sub = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
            text.push_str(&format!("{vis} mod {name} {{\n"));
            let at = start + lines_so_far(&text, &mut seen);
            let body = load_file(p.as_path(), &disp, sub.as_path(), disp_dir, at, map, cfg, open, None)
                .map_err(|e| at_mod(e, &p, declaration))?;
            text.push_str(&body);
            text.push_str("\n}\n");
            map.segs.push((start + lines_so_far(&text, &mut seen) - 1, fi, end_line));
            continue;
        }
        let a = mod_dir.join(format!("{}.rs", fs_name(&name)).as_str());
        let b = mod_dir.join(fs_name(&name)).join("mod.rs");
        map.probes.push(a.clone());
        map.probes.push(b.clone());
        if a.is_file() && b.is_file() {
            return Err(ambiguous(&name, &a, &b, declaration));
        }
        let (p, disp, sub, sub_disp) = if a.exists() {
            (a, join_disp(disp_dir, &format!("{}.rs", fs_name(&name))), mod_dir.join(fs_name(&name)), join_disp(disp_dir, fs_name(&name)))
        } else if b.exists() {
            (b, join_disp(disp_dir, &format!("{}/mod.rs", fs_name(&name))), mod_dir.join(fs_name(&name)), join_disp(disp_dir, fs_name(&name)))
        } else {
            return Err(mod_not_found(display, &src, &name));
        };
        text.push_str(&format!("{vis} mod {name} {{\n"));
        let at = start + lines_so_far(&text, &mut seen);
        let body = load_file(p.as_path(), &disp, sub.as_path(), &sub_disp, at, map, cfg, open, None)
            .map_err(|e| at_mod(e, &p, declaration))?;
        text.push_str(&body);
        text.push_str("\n}\n");
        // (the `}` line counts as following the last line of the original file)
        map.segs.push((start + lines_so_far(&text, &mut seen) - 1, fi, end_line));
    }
    hoist_macro_mods(text, path, mod_dir, disp_dir, start, map, cfg, open, fi, end_line)
}

/// `mod x;` declared in the body of a `macro_rules!` that this file invokes at its own module level (outside inline
/// modules): rustc reads x.rs where the macro is invoked, as a module of the invoking file (libc 0.2's `prelude!`,
/// defined in src/macros.rs and invoked in src/lib.rs, declares `mod types;`: src/types.rs). The file is read here,
/// appended as `pub mod x { .. }`, and the declaration in the macro's body is blanked so the expansion does not
/// declare the module a second time. Invocations inside inline modules are left as they were.
#[allow(clippy::too_many_arguments)]
fn hoist_macro_mods(text: String, path: &Path, mod_dir: &Path, disp_dir: &str, start: u32, map: &mut SrcMap, cfg: &crate::cfg::CfgSet, open: &mut Vec<(String, String)>, fi: u32, end_line: u32) -> Result<String, String> {
    // (its `!` first: a text with none defines no macro)
    if memchr::memchr(b'!', text.as_bytes()).is_none()
        || memchr::memmem::find(text.as_bytes(), b"macro_rules").is_none() || memchr::memmem::find(text.as_bytes(), b"mod").is_none() {
        return Ok(text);
    }
    let b = text.as_bytes();
    let mut toks = crate::lexer::tokenize_shared(b);
    // (a raw name as one token, as load_mods does: `mod r#ref;` in a macro's body declares `ref.rs`)
    if text.contains("r#") {
        let mut m: Vec<(u8, usize, usize)> = Vec::with_capacity(toks.len());
        let mut k = 0;
        while k < toks.len() {
            if k + 2 < toks.len() && toks[k].0 == 0 && &b[toks[k].1..toks[k].2] == b"r" && toks[k + 1].0 == 1 && b[toks[k + 1].1] == b'#' && toks[k + 1].1 == toks[k].2 && toks[k + 2].0 == 0 && toks[k + 2].1 == toks[k + 1].2 {
                m.push((0, toks[k].1, toks[k + 2].2));
                k += 3;
                continue;
            }
            m.push(toks[k]);
            k += 1;
        }
        toks = std::sync::Arc::new(m);
    }
    let tk = |k: usize| -> &[u8] { &b[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && b[toks[k].1] == c;
    let opens = |k: usize| is_sym(k, b'{') || is_sym(k, b'(') || is_sym(k, b'[');
    let closes = |k: usize| is_sym(k, b'}') || is_sym(k, b')') || is_sym(k, b']');
    // The macros' bodies and their out-of-line module declarations.
    let mut bodies: Vec<(usize, usize)> = vec![];
    let mut decls = vec![];
    // (the macros each macro's body calls: `outer!()` that calls `inner!()`, whose body declares the module)
    let mut calls: Vec<(String, Vec<String>)> = vec![];
    let mut k = 0;
    while k + 3 < toks.len() {
        // (to the next identifier of `macro_rules`'s length: one test passes each token)
        match toks[k..toks.len() - 3].iter().position(|&(kind, a, e)| kind == 0 && e - a == 11) {
            Some(p) => k += p,
            None => break,
        }
        if toks[k].0 == 0 && tk(k) == b"macro_rules" && is_sym(k + 1, b'!') && toks[k + 2].0 == 0 && opens(k + 3) {
            let name = String::from_utf8_lossy(tk(k + 2)).into_owned();
            let (mut d, mut j) = (0i32, k + 3);
            while j < toks.len() {
                if opens(j) {
                    d += 1;
                } else if closes(j) {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                j += 1;
            }
            bodies.push((k + 3, j));
            let mut called = vec![];
            let mut m = k + 4;
            while m + 2 < j {
                if toks[m].0 == 0 && tk(m) == b"mod" && toks[m + 1].0 == 0 && is_sym(m + 2, b';') {
                    // (with its visibility, `pub` / `pub(crate)`, and its attributes, as blank_mod_decls takes them)
                    let start = module_attr_start(b, &toks, m);
                    let (attr, disabled, path, _) = attrs_before(&text, b, &toks, start, cfg);
                    decls.push((name.clone(), String::from_utf8_lossy(tk(m + 1)).into_owned(), path, toks[attr].1, toks[m + 2].2, disabled));
                    m += 3;
                    continue;
                }
                if toks[m].0 == 0 && is_sym(m + 1, b'!') && tk(m) != b"macro_rules" {
                    called.push(String::from_utf8_lossy(tk(m)).into_owned());
                }
                m += 1;
            }
            calls.push((name.clone(), called));
            k = j + 1;
            continue;
        }
        k += 1;
    }
    if decls.is_empty() {
        return Ok(text);
    }
    // 2. which of those macros this file invokes at its own module level: outside fn bodies, impls and inline
    //  modules, but also in another macro's arguments (`cfg_if! { if #[cfg(..)] { prelude!(); } }`). A call in a fn
    //  body declares the module in that block; zustc leaves it as it was. Then the macros they call, and so on
    let mut invoked: Vec<String> = vec![];
    // (each open bracket: whether it is a macro call's arguments, or inside them)
    let mut stack: Vec<bool> = vec![];
    let mut k = 0;
    while k < toks.len() {
        if let Some(&(_, e)) = bodies.iter().find(|&&(s, _)| s == k) {
            k = e + 1;
            continue;
        }
        if opens(k) {
            stack.push((k >= 1 && is_sym(k - 1, b'!')) || stack.last() == Some(&true));
        } else if closes(k) {
            stack.pop();
        } else if stack.iter().all(|&m| m) && toks[k].0 == 0 && k + 1 < toks.len() && is_sym(k + 1, b'!') && !(k >= 1 && is_sym(k - 1, b':')) {
            let n = String::from_utf8_lossy(tk(k)).into_owned();
            if calls.iter().any(|c| c.0 == n) && !invoked.contains(&n) {
                invoked.push(n);
            }
        }
        k += 1;
    }
    let mut i = 0;
    while i < invoked.len() {
        let more: Vec<String> = calls.iter().filter(|c| c.0 == invoked[i]).flat_map(|c| c.1.iter().cloned()).collect();
        for n in more {
            if calls.iter().any(|c| c.0 == n) && !invoked.contains(&n) {
                invoked.push(n);
            }
        }
        i += 1;
    }
    let mut out = b.to_vec();
    let mut mods: Vec<(String, Option<String>)> = vec![];
    for (mac, m, pa, s, e, disabled) in &decls {
        if !invoked.contains(mac) {
            continue;
        }
        for c in &mut out[*s..*e] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
        if !disabled && !mods.iter().any(|x| &x.0 == m) {
            mods.push((m.clone(), pa.clone()));
        }
    }
    let mut text = String::from_utf8(out).map_err(|e| e.to_string())?;
    // (the text's lines, counted on from the last count as it grows: lines_so_far)
    let mut seen = (0, 0);
    // 3. the modules' files, beside the invoking file, appended as at the top level
    for (name, pa) in mods {
        let (p, disp, sub, sub_disp) = if let Some(pa) = pa {
            let p = path.parent().unwrap_or(Path::new(".")).join(pa.as_str());
            map.probes.push(p.clone());
            let sub = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
            (p, join_disp(disp_dir, &pa), sub, disp_dir.to_string())
        } else {
            let a = mod_dir.join(format!("{}.rs", fs_name(&name)));
            let c = mod_dir.join(fs_name(&name)).join("mod.rs");
            map.probes.push(a.clone());
            map.probes.push(c.clone());
            if a.exists() {
                (a, join_disp(disp_dir, &format!("{}.rs", fs_name(&name))), mod_dir.join(fs_name(&name)), join_disp(disp_dir, fs_name(&name)))
            } else if c.exists() {
                (c, join_disp(disp_dir, &format!("{}/mod.rs", fs_name(&name))), mod_dir.join(fs_name(&name)), join_disp(disp_dir, fs_name(&name)))
            } else {
                return Err(format!("{}: file not found for module `{name}` (declared by a macro invoked here)", path.display()));
            }
        };
        text.push_str(&format!("\npub mod {name} {{\n"));
        let at = start + lines_so_far(&text, &mut seen);
        let body = load_file(p.as_path(), &disp, sub.as_path(), &sub_disp, at, map, cfg, open, None)?;
        text.push_str(&body);
        text.push_str("\n}\n");
        map.segs.push((start + lines_so_far(&text, &mut seen) - 1, fi, end_line));
    }
    Ok(text)
}

/// The file as written declares `mod name;` (an ordinary declaration: its file is only where its module path says)
fn written_mod(raw: &str, name: &str) -> bool {
    if !raw.contains(name) {
        return false;
    }
    // (on the tokens, so not in a comment or string; and outside the bodies of `macro_rules!`: a declaration in one
    // is the macro's, made where it is called)
    let b = raw.as_bytes();
    let toks = crate::lexer::tokenize(b);
    let tk = |k: usize| &b[toks[k].1..toks[k].2];
    let sym = |k: usize, c: u8| k < toks.len() && toks[k].0 == 1 && b[toks[k].1] == c;
    let mut i = 0;
    while i < toks.len() {
        if toks[i].0 == 0 && tk(i) == b"macro_rules" && sym(i + 1, b'!') && (sym(i + 3, b'{') || sym(i + 3, b'(') || sym(i + 3, b'[')) {
            let mut d = 0i32;
            let mut j = i + 3;
            while j < toks.len() {
                if sym(j, b'{') || sym(j, b'(') || sym(j, b'[') {
                    d += 1;
                } else if sym(j, b'}') || sym(j, b')') || sym(j, b']') {
                    d -= 1;
                    if d == 0 {
                        break;
                    }
                }
                j += 1;
            }
            i = j + 1;
            continue;
        }
        if toks[i].0 == 0 && tk(i) == b"mod" && i + 2 < toks.len() && toks[i + 1].0 == 0 && tk(i + 1) == name.as_bytes() && sym(i + 2, b';') {
            return true;
        }
        // (a raw name, `mod r#leaf;`: `r`, `#` and the name, as load_mods merges them)
        if let Some(n) = name.strip_prefix("r#") {
            if toks[i].0 == 0 && tk(i) == b"mod" && i + 4 < toks.len() && tk(i + 1) == b"r" && sym(i + 2, b'#') && tk(i + 3) == n.as_bytes() && sym(i + 4, b';') {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn join_disp(dir: &str, rest: &str) -> String {
    if dir.is_empty() { rest.to_string() } else { format!("{dir}/{rest}") }
}

/// Blanks top-level `[pub[(..)]] mod x;` items, giving (name, is #[cfg(test)]); `#[cfg(test)]` ones are not read
/// A `mod x;` inside inline modules (`mod a { #[path = "d"] mod b { mod x; } }`): where it is in the text and the
/// directories of the modules around it, outermost first (Ok: the module's name, Err: its `#[path]`)
type Nested = Option<(usize, Vec<Result<String, String>>)>;

/// The first attribute token, whether the module is disabled, its `path` override, and whether it imports macros.
fn attrs_before(src: &str, s: &[u8], toks: &[(u8, usize, usize)], mut b: usize, cfg: &crate::cfg::CfgSet) -> (usize, bool, Option<String>, bool) {
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let mut cfg_test = false;
    let mut path_attr: Option<String> = None;
    let mut import_macros = false;
    while b >= 1 && is_sym(b - 1, b']') {
        let mut j = b - 1;
        while j > 0 && !is_sym(j, b'[') {
            j -= 1;
        }
        if j >= 1 && is_sym(j - 1, b'#') {
            let attr = &src[toks[j].1..toks[b - 1].2];
            // (`#[path = "bool.rs"]`: the file to read, relative to this file's directory)
            apply_module_attr(&attr[1..attr.len() - 1], cfg, &mut cfg_test, &mut path_attr, &mut import_macros);
            b = j - 1;
        } else {
            break;
        }
    }
    (b, cfg_test, path_attr, import_macros)
}

/// Apply the attributes that decide whether a module file may be read
/// and which path it uses, including attributes expanded by cfg_attr.
fn apply_module_attr(attr: &str, cfg: &crate::cfg::CfgSet, disabled: &mut bool, path: &mut Option<String>, import_macros: &mut bool) {
    use crate::cfg;
    let attr = cfg::trim_trivia(attr);
    *import_macros |= is_macro_use_attr(attr);
    if let Some(inner) = attr.strip_prefix("cfg_attr").map(cfg::trim_trivia)
        .and_then(|rest| rest.strip_prefix('(')).and_then(|rest| rest.trim_end().strip_suffix(')'))
    {
        let entries = cfg::attr_entries(inner);
        if let Some((predicate, attrs)) = entries.split_first() {
            let predicate = cfg::blank_comments(predicate);
            if cfg::cfg_check(predicate.trim()).is_ok() && cfg::cfg_holds(predicate.trim(), cfg) {
                for attr in attrs.iter().rev() {
                    apply_module_attr(attr, cfg, disabled, path, import_macros);
                }
            }
        }
    } else if let Some(inner) = attr.strip_prefix("cfg").map(cfg::trim_trivia)
        .and_then(|rest| rest.strip_prefix('(')).and_then(|rest| rest.trim_end().strip_suffix(')'))
    {
        let predicate = cfg::blank_comments(inner);
        let predicate = predicate.trim();
        *disabled |= cfg::cfg_check(predicate).is_ok() && !cfg::cfg_holds(predicate, cfg);
    } else if let Some(value) = attr.strip_prefix("path").map(cfg::trim_trivia)
        .and_then(|rest| rest.strip_prefix('=')).and_then(|value| cfg::str_value(cfg::blank_comments(value).trim()))
    {
        *path = Some(value);
    }
}

pub(crate) fn is_macro_use_attr(attr: &str) -> bool {
    let is_macro_use = |item: &str| {
        let item = crate::cfg::trim_trivia(item);
        item.strip_prefix("r#").unwrap_or(item).strip_prefix("macro_use")
            .is_some_and(|trailing| crate::cfg::trim_trivia(trailing).is_empty())
    };
    // Configuring a module may already have replaced a cfg_attr predicate with its active entries.
    is_macro_use(attr) || (attr.contains("macro_use") && attr.contains(',') && crate::cfg::attr_entries(attr).into_iter().any(is_macro_use))
}

/// Diagnose malformed metadata in a module's written path attributes before using any path.
#[cold]
fn module_path_meta_error(src: &str, tokens: &[(u8, usize, usize)], start: usize, end: usize) -> Option<String> {
    let token = |i: usize| tokens.get(i).map_or("", |&(_, a, b)| &src[a..b]);
    let error = |at: usize, message: String| {
        let before = &src[..tokens[at].1];
        let line = line_count(before) + 1;
        let column = before.rsplit('\n').next().unwrap_or_default().chars().count() + 1;
        format!("{line}:{column}: {message}")
    };
    let mut cursor = start;
    while cursor + 2 < end && token(cursor) == "#" && token(cursor + 1) == "[" {
        let mut depth = 1;
        let close = (cursor + 2..end).find(|&i| {
            match token(i) {
                "[" => depth += 1,
                "]" => depth -= 1,
                _ => {}
            }
            depth == 0
        })?;
        if token(cursor + 2) == "path" {
            let input = cursor + 3;
            match token(input) {
                "=" if input + 1 == close => return Some(error(close, "expected expression, found `]`".into())),
                "(" | "[" | "{" => {
                    let mut nesting = 1;
                    let group_end = (input + 1..close).find(|&i| {
                        match token(i) {
                            "(" | "[" | "{" => nesting += 1,
                            ")" | "]" | "}" => nesting -= 1,
                            _ => {}
                        }
                        nesting == 0
                    })?;
                    if group_end + 1 < close {
                        let found = token(group_end + 1);
                        return Some(error(group_end + 1, format!("expected `]`, found `{found}`")));
                    }
                    if !inside_macro_tokens(src.as_bytes(), &tokens[..cursor]) {
                        return Some(error(cursor, "malformed `path` attribute input".into()));
                    }
                }
                "=" if input + 2 == close && crate::cfg::str_value(token(input + 1)).is_some() => {}
                "]" | "=" if !inside_macro_tokens(src.as_bytes(), &tokens[..cursor]) => {
                    return Some(error(cursor, "malformed `path` attribute input".into()));
                }
                "]" | "=" => {}
                ":" if token(input + 1) == ":" => {}
                found => return Some(error(input, format!("expected one of `(`, `::`, `=`, `[`, `]`, or `{{`, found `{found}`"))),
            }
        }
        cursor = close + 1;
    }
    None
}

/// The first token of a module's visibility, or `mod` if none was written.
pub(crate) fn module_attr_start(src: &[u8], tokens: &[(u8, usize, usize)], module: usize) -> usize {
    let token = |i: usize| &src[tokens[i].1..tokens[i].2];
    let Some(previous) = module.checked_sub(1) else { return module };
    if token(previous) == b"pub" {
        return previous;
    }
    if token(previous) == b")"
        && let Some(open) = (0..previous).rev().find(|&i| token(i) == b"(")
        && let Some(visibility) = open.checked_sub(1).filter(|&i| token(i) == b"pub")
    {
        return visibility;
    }
    module
}

#[derive(Debug)]
struct ModuleFile {
    declaration: usize,
    name: String,
    path_attr: Option<String>,
    nested: Nested,
    private: bool,
    import_macros: bool,
}

pub(crate) const BLOCK_FILE_MODULE: &str = "cannot declare a file module inside a block unless it has a path attribute";

/// Module declarations in unexpanded macro tokens are interpreted at their expansion site.
#[cold]
fn inside_macro_tokens(src: &[u8], tokens: &[(u8, usize, usize)]) -> bool {
    enclosing_macro(src, tokens).is_some()
}

fn enclosing_macro(src: &[u8], tokens: &[(u8, usize, usize)]) -> Option<usize> {
    let token = |i: usize| &src[tokens[i].1..tokens[i].2];
    let mut closed = 0;
    for (i, &(kind, start, end)) in tokens.iter().enumerate().rev() {
        if kind != 1 || end != start + 1 {
            continue;
        }
        match src[start] {
            b')' | b']' | b'}' => closed += 1,
            b'(' | b'[' | b'{' if closed != 0 => closed -= 1,
            b'(' | b'[' | b'{' => {
                let invocation = i >= 1 && token(i - 1) == b"!";
                let definition = i >= 3 && token(i - 2) == b"!" && token(i - 3) == b"macro_rules";
                if invocation || definition {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The file-level calls of the file's own macros whose `mod x;` are the macro's to read or to write
#[derive(Default)]
struct ModuleCalls {
    /// The source with the declarations `modules` has taken out of the macros' bodies
    source: Option<String>,
    /// The calls, in that source: a `mod x;` in their arguments is tokens for the macro
    calls: Vec<(usize, usize)>,
    /// The modules the calls declare
    modules: Vec<ModuleFile>,
}

/// Calls of a macro that matches `mod $name:ident;` or writes `mod $name;` beside other items (pest's
/// `char_property_functions! { mod binary; static NAMES = [ALPHABETIC,]; }`): the arguments stay as they are written, and
/// the modules the expansion declares are read as this file's. The other items are left for the ordinary expansion.
/// None where there is no such call, or it cannot be followed: a `mod x;` of its arguments is then read in its place, as
/// for a macro that takes items
fn module_calls(src: &str, cfg: &crate::cfg::CfgSet) -> Option<ModuleCalls> {
    if !crate::macros::names_module_by_metavariable(src) {
        return None;
    }
    let bytes = src.as_bytes();
    let tokens = crate::lexer::tokenize(bytes);
    let (close, depth) = crate::macros::brackets(bytes, &tokens);
    let token = |i: usize| tokens.get(i).map_or(&[][..], |&(_, a, b)| &bytes[a..b]);
    struct Definition<'a> {
        name: &'a [u8],
        start: usize,
        end: usize,
        matches: bool,
        /// The declarations its body writes: the text to take out, and what to put there
        declares: Vec<(usize, usize, String)>,
        calls: Vec<&'a [u8]>,
        unknown: bool,
    }
    let mut definitions: Vec<Definition> = vec![];
    let mut invocations = vec![];
    let mut inner_calls = vec![];
    let mut i = 0;
    while i + 2 < tokens.len() {
        if token(i) == b"macro_rules" && token(i + 1) == b"!" && let Some(&end) = close.get(i + 3).filter(|&&end| end != usize::MAX) {
            let mut definition = Definition { name: token(i + 2), start: tokens[i].1, end: tokens[end].2, matches: false, declares: vec![], calls: vec![], unknown: depth[i] != 0 };
            for j in i + 4..end {
                if token(j) == b"mod" && token(j + 1) == b"$" {
                    if token(j + 3) == b":" && token(j + 5) == b";" {
                        definition.matches = true;
                    } else if token(j + 3) == b";" {
                        // (its visibility may be a variable, `$vis mod $name;`, and so may its attributes, `$(#[$attr])*`)
                        let variable = token(j - 2) == b"$" && tokens[j - 1].0 == 0;
                        let visibility = if variable { j - 2 } else { module_attr_start(bytes, &tokens, j) };
                        let (mut start, ..) = attrs_before(src, bytes, &tokens, visibility, cfg);
                        if token(start - 1) == b"*" && let Some(open) = (i + 4..start).rev().find(|&open| close[open] == start - 2)
                            && token(open - 1) == b"$" && token(open + 1) == b"#"
                        {
                            (start, ..) = attrs_before(src, bytes, &tokens, open - 1, cfg);
                        }
                        // (what else is before it would go to the next item)
                        definition.unknown |= !matches!(token(start - 1), b"{" | b"(" | b"[" | b";" | b"}");
                        // (a repetition keeps a variable to count by)
                        let repeated = (i + 4..j).any(|open| close[open] != usize::MAX && close[open] > j && token(open) == b"(" && token(open - 1) == b"$");
                        let mut text = if repeated { format!("const _: &str = stringify!(${});", String::from_utf8_lossy(token(j + 2))) } else { String::new() };
                        text.extend(src[tokens[start].1..tokens[j + 3].2].chars().filter(|&c| c == '\n'));
                        definition.declares.push((tokens[start].1, tokens[j + 3].2, text));
                    }
                } else if tokens[j].0 == 0 && token(j + 1) == b"!" && close[j + 2] != usize::MAX {
                    definition.calls.push(token(j));
                }
            }
            definitions.push(definition);
            i = end + 1;
        } else if tokens[i].0 == 0 && token(i + 1) == b"!" && close[i + 2] != usize::MAX {
            if depth[i] == 0 && (i == 0 || matches!(token(i - 1), b";" | b"}" | b"]")) {
                let end = close[i + 2];
                let last = if token(end + 1) == b";" { end + 1 } else { end };
                invocations.push((i, last));
                i = last + 1;
            } else {
                inner_calls.push(token(i));
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    // (with the macros that call one)
    let closure = |own: &dyn Fn(&Definition) -> bool| {
        let mut names: Vec<&[u8]> = definitions.iter().filter(|d| own(d)).map(|d| d.name).collect();
        loop {
            let before = names.len();
            for d in &definitions {
                if !names.contains(&d.name) && d.calls.iter().any(|call| names.contains(call)) {
                    names.push(d.name);
                }
            }
            if names.len() == before {
                return names;
            }
        }
    };
    let (matching, declaring) = (closure(&|d| d.matches), closure(&|d| !d.declares.is_empty()));
    // (another module's macros may take the name past a `#[macro_use]`, not one a macro writes)
    let imports: Vec<usize> = tokens.iter().filter(|&&(_, a, b)| matches!(&bytes[a..b], b"macro_use" | b"r#macro_use"))
        .map(|t| t.1).filter(|&at| !definitions.iter().any(|d| d.start < at && at < d.end)).collect();
    let mut unfollowed = definitions.iter().any(|d| d.unknown && declaring.contains(&d.name)) || inner_calls.iter().any(|name| declaring.contains(name));
    let edits: Vec<&(usize, usize, String)> = definitions.iter().flat_map(|d| &d.declares).collect();
    // The text up to `end` with the declarations taken out of the macros
    let edited = |end: usize| {
        let (mut out, mut last) = (String::with_capacity(end), 0);
        for (a, b, text) in edits.iter().filter(|edit| edit.1 <= end) {
            out.push_str(&src[last..*a]);
            out.push_str(text);
            last = *b;
        }
        out.push_str(&src[last..end]);
        out
    };
    let mut kept = vec![];
    let mut modules = vec![];
    for (first, last) in invocations {
        let (start, end) = (tokens[first].1, tokens[last].2);
        let declares = declaring.contains(&token(first));
        let written = (first + 3..last).any(|j| token(j) == b"mod" && tokens[j + 1].0 == 0 && matches!(token(j + 2), b";" | b"#"));
        if !declares && !(written && matching.contains(&token(first))) {
            continue;
        }
        let known = definitions.iter().any(|d| d.name == token(first) && d.end <= start && !imports.iter().any(|&at| d.end <= at && at < start));
        let Some(expansion) = known.then(|| crate::macros::probe_expansion(&src[..start], &src[start..end], cfg)).flatten() else {
            unfollowed |= declares;
            continue;
        };
        let Some(declared) = declared_modules(&expansion, start, end, cfg) else {
            unfollowed |= declares;
            continue;
        };
        if !declared.is_empty() {
            // (each by a declaration of a macro's body, which is taken out: not one passed on from the arguments)
            let rest = crate::macros::probe_expansion(&edited(start), &src[start..end], cfg).and_then(|text| declared_modules(&text, start, end, cfg));
            if !declares || rest.is_none_or(|rest| !rest.is_empty()) {
                unfollowed |= declares;
                continue;
            }
        }
        kept.push((start, end, !declared.is_empty()));
        modules.extend(declared);
    }
    if unfollowed {
        kept.retain(|call| !call.2);
        modules.clear();
    }
    if kept.is_empty() {
        return None;
    }
    let mut calls: Vec<(usize, usize)> = kept.iter().map(|call| (call.0, call.1)).collect();
    if modules.is_empty() {
        return Some(ModuleCalls { source: None, calls, modules });
    }
    let moved = |at: usize| edited(at).len();
    for call in &mut calls {
        *call = (moved(call.0), moved(call.1));
    }
    for module in &mut modules {
        module.declaration = moved(module.declaration);
        if let Some((at, _)) = &mut module.nested {
            *at = moved(*at);
        }
    }
    Some(ModuleCalls { source: Some(edited(src.len())), calls, modules })
}

/// The `mod x;` at the top level of the expansion of a call at start..end. None when a module or a block of it has one
fn declared_modules(expansion: &str, start: usize, end: usize, cfg: &crate::cfg::CfgSet) -> Option<Vec<ModuleFile>> {
    let bytes = expansion.as_bytes();
    let tokens = crate::lexer::tokenize(bytes);
    let (close, depth) = crate::macros::brackets(bytes, &tokens);
    let token = |i: usize| tokens.get(i).map_or(&[][..], |&(_, a, b)| &bytes[a..b]);
    let mut modules = vec![];
    let mut i = 0;
    while i + 2 < tokens.len() {
        // (a macro's definition or a call left in it holds tokens)
        if token(i) == b"!" {
            let open = if close[i + 1] == usize::MAX { i + 2 } else { i + 1 };
            i = close.get(open).filter(|&&end| end != usize::MAX).map_or(i, |&end| end) + 1;
            continue;
        }
        let raw = token(i + 1) == b"r" && token(i + 2) == b"#";
        let name = if raw { i + 3 } else { i + 1 };
        if token(i) == b"mod" && tokens.get(name).is_some_and(|t| t.0 == 0) && token(name + 1) == b";" {
            if depth[i] != 0 {
                return None;
            }
            let visibility = module_attr_start(bytes, &tokens, i);
            let private = visibility == i || expansion[tokens[visibility].1..tokens[i].1].split_whitespace().collect::<String>() == "pub(self)";
            let (_, disabled, path_attr, import_macros) = attrs_before(expansion, bytes, &tokens, visibility, cfg);
            if !disabled {
                let text = String::from_utf8_lossy(token(name));
                modules.push(ModuleFile {
                    declaration: start,
                    name: if raw { format!("r#{text}") } else { text.into_owned() },
                    path_attr,
                    nested: import_macros.then(|| (end, vec![])),
                    private,
                    import_macros,
                });
            }
            i = name + 2;
            continue;
        }
        i += 1;
    }
    Some(modules)
}

#[inline(never)]
fn blank_mod_decls(src: &str, cfg: &crate::cfg::CfgSet, calls: &[(usize, usize)]) -> Result<(String, Vec<ModuleFile>), String> {
    // (the branches of `cfg_if!` calls not taken: their `mod x;` is blanked and not read)
    let not_taken = crate::cfg::cfg_if_not_taken(src, cfg);
    let s = src.as_bytes();
    let mut toks = crate::lexer::tokenize_shared(s);
    // (a raw name, `r`, `#` and the name adjacent, as one: `mod r#ref;` (zerocopy, #374) declares `ref.rs`)
    if src.contains("r#") {
        let mut m: Vec<(u8, usize, usize)> = Vec::with_capacity(toks.len());
        let mut k = 0;
        while k < toks.len() {
            if k + 2 < toks.len() && toks[k].0 == 0 && &s[toks[k].1..toks[k].2] == b"r" && toks[k + 1].0 == 1 && s[toks[k + 1].1] == b'#' && toks[k + 1].1 == toks[k].2 && toks[k + 2].0 == 0 && toks[k + 2].1 == toks[k + 1].2 {
                m.push((0, toks[k].1, toks[k + 2].2));
                k += 3;
                continue;
            }
            m.push(toks[k]);
            k += 1;
        }
        toks = std::sync::Arc::new(m);
    }
    let tok = |k: usize| -> &[u8] { &s[toks[k].1..toks[k].2] };
    let is_sym = |k: usize, c: u8| toks[k].0 == 1 && toks[k].2 == toks[k].1 + 1 && s[toks[k].1] == c;
    let mut out = s.to_vec();
    let mut kids = vec![];
    let mut depth = 0i32;
    // Open inline modules track their depth, directory, and cfg state.
    let mut inline: Vec<(i32, Result<String, String>, bool)> = vec![];
    let mut k = 0;
    while k < toks.len() {
        // (most tokens are none of `{`, `}`, `mod` and `macro_rules`, which the branches below look for: one test of
        //  the kind and the length passes them)
        let (kind, a, e) = toks[k];
        // (a call that takes its `mod x;` as tokens: module_calls)
        if let Some(&(_, end)) = calls.iter().find(|&&(start, end)| start <= a && a < end) {
            k += toks[k..].partition_point(|t| t.1 < end);
            continue;
        }
        if !(kind == 1 && e == a + 1 && (s[a] == b'{' || s[a] == b'}')) && !(kind == 0 && (e - a == 3 || e - a == 11)) {
            k += 1;
            continue;
        }
        // (the body of `macro_rules! name { .. }` (or `( .. );` / `[ .. ];`) defined at the file's own level is tokens,
        //  not items: a `mod x;` there is declared where the macro is invoked (hoist_macro_mods). A macro inside an
        //  inline module is invoked there too, as far as zustc follows: its `mod x;` is read in that module, as before)
        if inline.is_empty() && toks[k].0 == 0 && tok(k) == b"macro_rules" && k + 3 < toks.len() && is_sym(k + 1, b'!') && toks[k + 2].0 == 0 {
            let open = k + 3;
            if is_sym(open, b'{') || is_sym(open, b'(') || is_sym(open, b'[') {
                let mut d = 0i32;
                let mut j = open;
                while j < toks.len() {
                    if is_sym(j, b'{') || is_sym(j, b'(') || is_sym(j, b'[') {
                        d += 1;
                    } else if is_sym(j, b'}') || is_sym(j, b')') || is_sym(j, b']') {
                        d -= 1;
                        if d == 0 {
                            break;
                        }
                    }
                    j += 1;
                }
                k = j + 1;
                continue;
            }
        }
        if is_sym(k, b'{') {
            depth += 1;
        } else if is_sym(k, b'}') {
            if inline.last().is_some_and(|m| m.0 == depth) {
                inline.pop();
            }
            depth -= 1;
        } else if toks[k].0 == 0 && tok(k) == b"mod" && k + 2 < toks.len() && toks[k + 1].0 == 0 && is_sym(k + 2, b'{') {
            let start = module_attr_start(s, &toks, k);
            let (attr, disabled, mut pa, _) = attrs_before(src, s, &toks, start, cfg);
            if attr < start && !disabled && !inline.iter().any(|(_, _, disabled)| *disabled)
                && !not_taken.iter().any(|&(a, e)| a <= toks[k].1 && toks[k].1 < e)
                && src[toks[attr].1..toks[start].1].contains("path")
                && let Some(error) = module_path_meta_error(src, &toks, attr, start)
            {
                return Err(error);
            }
            // (an inner `#![path = "d"]` right inside the braces)
            if let Some(r) = src[toks[k + 2].2..].trim_start().strip_prefix("#![") {
                if let Some(r) = r.trim_start().strip_prefix("path").map(str::trim_start).and_then(|r| r.strip_prefix('=')) {
                    if let Some(v) = r.trim_start().strip_prefix('"').and_then(|v| v.find('"').map(|e| &v[..e])) {
                        pa = Some(v.to_string());
                    }
                }
            }
            let name = String::from_utf8_lossy(tok(k + 1)).into_owned();
            inline.push((depth + 1, pa.ok_or_else(|| fs_name(&name).to_string()), disabled));
        } else if toks[k].0 == 0 && tok(k) == b"mod" && k + 2 < toks.len() && toks[k + 1].0 == 0 && is_sym(k + 2, b';') {
            let nested = (depth != 0).then(|| (toks[k + 2].2, inline.iter().map(|m| m.1.clone()).collect::<Vec<_>>()));
            // (also erases the `pub` / `pub(crate)` and `#[..]` before it)
            let mut b = module_attr_start(s, &toks, k);
            // (a private `mod x;` stays private where its file goes in: `pub(self) mod x { .. }`, so a glob of the module
            //  does not bring it (libc's unix/linux_like `mod linux;` beside new's `pub(crate) mod linux;`))
            // (`pub(self)` is private too)
            let private = b == k || src[toks[b].1..toks[k].1].split_whitespace().collect::<String>() == "pub(self)";
            let (b2, cfg_test, path_attr, import_macros) = attrs_before(src, s, &toks, b, cfg);
            // An item inside a delimited macro argument may be discarded or
            // relocated. Keep its attributes through matching. A direct module
            // item in a wrapper (including one defined in a parent file) still
            // needs normal file discovery before expansion.
            if path_attr.is_some() && let Some(open) = enclosing_macro(s, &toks[..k])
                && open >= 2 && open + 1 < b2 && is_sym(open - 1, b'!') && tok(open - 2) != b"cfg_if"
                && matches!(tok(open + 1), b"[" | b"(" | b"{")
                && !(2..open - 2).any(|j| tok(j) == tok(open - 2) && is_sym(j - 1, b'!') && tok(j - 2) == b"macro_rules")
            {
                k += 3;
                continue;
            }
            b = b2;
            // (`#[macro_use] mod m;`: m's macros are usable right after the declaration, so its file goes in at that
            // place, not after the file's end: serde_core's `#[macro_use] mod crate_root; crate_root!();`)
            let nested = nested.or_else(|| import_macros.then(|| (toks[k + 2].2, vec![])));
            for c in &mut out[toks[b].1..toks[k + 2].2] {
                if *c != b'\n' {
                    *c = b' ';
                }
            }
            let at = toks[k].1;
            if !cfg_test && !inline.iter().any(|(_, _, disabled)| *disabled)
                && !not_taken.iter().any(|&(a, e)| a <= at && at < e)
            {
                if b < k && src[toks[b].1..toks[k].1].contains("path")
                    && let Some(error) = module_path_meta_error(src, &toks, b, k)
                {
                    return Err(error);
                }
                if path_attr.is_none() && depth > inline.len() as i32 {
                    // A path on an inline ancestor starts a module directory even
                    // inside a block. Only later unowned braces count as blocks.
                    let owner = inline.iter().rposition(|(_, path, _)| path.is_ok());
                    let module_depth = owner.map_or(inline.len() as i32, |i| {
                        inline[i].0 + (inline.len() - i - 1) as i32
                    });
                    if depth > module_depth && !inside_macro_tokens(s, &toks[..k]) {
                        let before = &src[..at];
                        let line = line_count(before) + 1;
                        let column = before.rsplit('\n').next().unwrap_or_default().chars().count() + 1;
                        return Err(format!("{line}:{column}: {BLOCK_FILE_MODULE}"));
                    }
                }
                let name = String::from_utf8_lossy(tok(k + 1)).into_owned();
                kids.push(ModuleFile { declaration: at, name, path_attr, nested, private, import_macros });
            }
            k += 3;
            continue;
        }
        k += 1;
    }
    Ok((String::from_utf8(out).map_err(|e| e.to_string())?, kids))
}

#[cfg(test)]
mod circular_tests {
    #[test]
    fn missing_files_point_to_the_declaration_or_include() {
        let dir = std::env::temp_dir().join(format!("srcmap_missing_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = crate::cfg::CfgSet::default();
        for (text, place) in [
            ("#[path = \"missing.rs\"]\npub mod m;", "2:5:"),
            ("mod m {\n    #[path = \"missing.rs\"]\n    mod n;\n}", "3:5:"),
            ("fn f() {\n    include!(\"missing.rs\"); }", "2:5:"),
            ("fn f() {\n    let _ = include_str!(\"missing.rs\"); }", "2:13:"),
            ("fn f() {\n    let _ = include_bytes!(\"missing.rs\"); }", "2:13:"),
        ] {
            std::fs::write(dir.join("a.rs"), text).unwrap();
            let e = super::load_crate(&dir.join("a.rs"), "src/main.rs", &cfg).unwrap_err();
            assert!(e.starts_with(&format!("src/main.rs:{place}")) && e.contains("missing.rs"), "{e}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A module that includes itself, or two that include each other, is an error, not an endless recursion
    /// (tests/ui parser/circular_modules_main.rs, circular-module-with-doc-comment-issue-97589)
    #[test]
    fn circular_modules() {
        let dir = std::env::temp_dir().join(format!("srcmap_circular_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.rs"), "#[path = \"b.rs\"]\nmod b;\nfn main() {}\n").unwrap();
        std::fs::write(dir.join("b.rs"), "#[path = \"./a.rs\"]\nmod a;\n").unwrap();
        std::fs::write(dir.join("r.rs"), "pub mod s;\n").unwrap();
        std::fs::write(dir.join("s.rs"), "//! doc\n#[path = \"s.rs\"]\nmod s;\n").unwrap();
        std::fs::write(dir.join("ok.rs"), "#[path = \"b2.rs\"]\nmod b2;\n#[path = \"b2.rs\"]\nmod b3;\nfn main() {}\n").unwrap();
        std::fs::write(dir.join("b2.rs"), "pub fn f() {}\n").unwrap();
        let cfg = crate::cfg::CfgSet::default();
        let e = super::load_crate(&dir.join("a.rs"), "src/main.rs", &cfg).unwrap_err();
        assert!(e.ends_with("src/b.rs:2:1: circular modules: src/main.rs -> src/b.rs -> src/main.rs"), "{e}");
        let e = super::load_crate(&dir.join("r.rs"), "src/lib.rs", &cfg).unwrap_err();
        assert!(e.ends_with("src/s.rs:3:1: circular modules: src/s.rs -> src/s.rs"), "{e}");
        // (the same file twice, side by side, is not a cycle)
        assert!(super::load_crate(&dir.join("ok.rs"), "src/main.rs", &cfg).is_ok());
        // (p/a.rs names `link/../a.rs` with p/link -> q/sub: that is q/a.rs, another file, not a cycle)
        #[cfg(unix)]
        {
            for d in ["p", "q/sub"] {
                std::fs::create_dir_all(dir.join(d)).unwrap();
            }
            std::os::unix::fs::symlink(dir.join("q/sub"), dir.join("p/link")).unwrap();
            std::fs::write(dir.join("p/a.rs"), "#[path = \"link/../a.rs\"]\nmod child;\nfn main() {}\n").unwrap();
            std::fs::write(dir.join("q/a.rs"), "pub fn f() {}\n").unwrap();
            let r = super::load_crate(&dir.join("p/a.rs"), "src/main.rs", &cfg);
            assert!(r.is_ok(), "{:?}", r.err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A loaded crate's text and map come back from their bytes as they were (a workspace build's load cache), and
    /// bytes cut short or with more after them are none
    #[test]
    fn encoded_load_reads_back() {
        let dir = std::env::temp_dir().join(format!("srcmap_encode_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.rs"), "extern crate core as kore;\nmod a;\n#[cfg(feature = \"x\")]\nfn off() { é }\npub fn f() -> u32 { a::g() }\n").unwrap();
        std::fs::write(dir.join("a.rs"), "pub fn g() -> u32 { 7 }\n").unwrap();
        let cfg = crate::cfg::CfgSet::default();
        let (text, mut map) = super::load_crate_overlay(&dir.join("lib.rs"), "src/lib.rs", &cfg, &[]).unwrap();
        map.colfix.push((3, 4, -2));
        map.externs.push((5, "extern crate x;".into()));
        map.cfg_err = Some("bad cfg".into());
        let bytes = map.encode(&text).unwrap();
        let (t2, m2) = super::SrcMap::decode(&bytes).unwrap();
        assert_eq!(t2, text);
        assert_eq!(format!("{m2:?}"), format!("{map:?}"));
        assert!(super::SrcMap::decode(&bytes[..bytes.len() - 1]).is_none());
        let mut more = bytes.clone();
        more.push(0);
        assert!(super::SrcMap::decode(&more).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `mod x;` in the body of a `macro_rules!` is tokens, not a declaration: it is found where the macro is
    /// invoked, beside the invoking file (libc 0.2's `prelude!` in src/macros.rs declares `mod types;`, invoked in
    /// src/lib.rs, which means src/types.rs)
    #[test]
    fn mod_decl_inside_macro_rules() {
        let dir = std::env::temp_dir().join(format!("srcmap_macro_mod_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.rs"), "#[macro_use]\nmod macros;\nprelude!();\npub fn f() -> types::T { 1 }\n").unwrap();
        std::fs::write(
            dir.join("macros.rs"),
            "macro_rules! prelude {\n    () => {\n        mod types;\n    };\n}\nmacro_rules! other [ () => { mod nowhere; } ];\n",
        )
        .unwrap();
        std::fs::write(dir.join("types.rs"), "pub type T = u8;\n").unwrap();
        let cfg = crate::cfg::CfgSet::default();
        let r = super::load_crate(&dir.join("lib.rs"), "src/lib.rs", &cfg);
        assert!(r.is_ok(), "{:?}", r.err());
        let (src, _) = r.unwrap();
        // (types.rs is read, as a module of the invoking file, and the macro no longer declares it again)
        assert!(src.contains("pub type T = u8;"), "{src}");
        assert!(!src.contains("mod types;"), "{src}");
        // (`mod nowhere;` belongs to a macro nobody invokes: nothing is read for it)
        assert!(src.contains("mod nowhere;"), "{src}");
        // (the `#[macro_use]` module goes in at its declaration, above the invocation)
        // (private as it was declared: `pub(self) mod`)
        assert!(src.find("pub(self) mod macros {").is_some_and(|m| src.find("prelude!").is_none_or(|c| m < c)), "{src}");
        assert!(src.contains("#[macro_use] pub(self) mod macros {"), "{src}");
        let e = crate::macros::expand(&src);
        assert!(e.is_ok(), "{e:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tmp_crate(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("srcmap_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (n, t) in files {
            let p = dir.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        dir
    }

    #[test]
    fn ambiguous_module_paths_point_to_the_declaration() {
        let cfg = crate::cfg::CfgSet::default();
        let dir = tmp_crate("both_mods", &[("main.rs", "\npub mod child;"), ("child.rs", ""), ("child/mod.rs", "")]);
        let err = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap_err();
        assert!(err.starts_with("src/main.rs:2:5: file for module `child` found at both"), "{err}");
        std::fs::write(dir.join("main.rs"), "#[path = \"child.rs\"] mod child;").unwrap();
        super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `mod x;` in a branch of `cfg_if!` that is not taken is not read (chacha20 0.10's backends.rs declares
    /// `mod avx512;` under `if #[cfg(all(chacha20_avx512, ..))]` and under `#[cfg(chacha20_avx512)]` in the else
    /// branch; its file uses AVX-512 intrinsics). A taken branch's module is read, nested calls too
    #[test]
    fn cfg_if_branch_not_taken_is_not_read() {
        let main = "cfg_if! {\n    if #[cfg(all(nothing_set, also_not))] {\n        mod fancy;\n    } else if #[cfg(target_os = \"nowhere\")] {\n        mod fancy;\n    } else {\n        cfg_if! {\n            if #[cfg(unix)] { mod plain; } else { mod fancy; }\n        }\n        #[cfg(nothing_set)]\n        mod fancy;\n    }\n}\nfn main() {}\n";
        let dir = tmp_crate("cfg_if_mods", &[("main.rs", main), ("plain.rs", "pub fn plain_fn() {}\n"), ("fancy.rs", "pub fn fancy_fn() {}\n")]);
        let cfg = crate::cfg::CfgSet::default();
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap();
        assert!(src.contains("plain_fn"), "{src}");
        assert!(!src.contains("fancy_fn"), "{src}");
    }

    /// A `mod x;` in a macro call's arguments under a cfg that does not hold is not read, when the macro adds a cfg
    /// of its own in front (tokio's `cfg_not_sync! { #[cfg(any(feature = "rt", ..))] pub(crate) mod notify; }`)
    #[test]
    fn false_cfg_in_macro_args_is_not_read() {
        let main = "macro_rules! wrap { ($($i:item)*) => { $( #[cfg(not(nothing_set))] $i )* } }\nwrap! {\n    #[cfg(any(nothing_set, all(unix, also_not)))]\n    mod fancy;\n    #[cfg(/* not in a normal build */ test)]\n    mod missing;\n    mod plain;\n}\nfn main() {}\n";
        let dir = tmp_crate("cfg_macro_args", &[("main.rs", main), ("plain.rs", "pub fn plain_fn() {}\n"), ("fancy.rs", "pub fn fancy_fn() {}\n")]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        assert!(src.contains("plain_fn"), "{src}");
        assert!(!src.contains("fancy_fn"), "{src}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cfg_attr_path_in_macro_args_picks_the_held_one() {
        let main = "macro_rules! wrap { ($($i:item)*) => { $( $i )* } }\nwrap! {\n    #[cfg_attr(all(nothing_set, unix), path = \"sel/fancy.rs\")]\n    #[cfg_attr(not(nothing_set), path = \"sel/plain.rs\")]\n    #[cfg_attr(any(nothing_set, also_not), path = \"sel/missing.rs\")]\n    mod selector;\n}\nfn main() {}\n";
        let dir = tmp_crate("cfg_attr_path_args", &[("main.rs", main), ("sel/plain.rs", "pub fn plain_fn() {}\n"), ("sel/fancy.rs", "pub fn fancy_fn() {}\n")]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        assert!(src.contains("plain_fn"), "{src}");
        assert!(!src.contains("fancy_fn"), "{src}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cfg_attr_paths_follow_all_active_module_attributes() {
        let main = r#"
macro_rules! wrap { ($($i:item)*) => { $($i)* } }
wrap! {
    #[cfg_attr(all(), cfg_attr(all(), path = "sel/chosen.rs"), doc = "module docs")]
    mod chosen;
    #[cfg_attr(all(), path = "inactive.rs", cfg(any()))]
    mod inactive;
    #[cfg_attr(all(), cfg(any()))]
    pub mod hidden {
        mod child;
    }
}
macro_rules! define {
    () => {
        #[cfg_attr(all(), cfg(any()), path = "another_inactive.rs")]
        mod inactive_in_definition;
    }
}
define!();
fn main() {}
"#;
        let dir = tmp_crate("cfg_attr_multiple_module_attrs", &[("main.rs", main), ("sel/chosen.rs", "pub fn chosen_fn() {}\n")]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        assert!(src.contains("chosen_fn"), "{src}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_module_path_metadata_keeps_source_positions() {
        let cfg = crate::cfg::CfgSet::default();
        for (src, diagnostic) in [
            ("#[path*] mod child;", "1:7: expected one of"),
            ("// module path\n#[path = ] mod child {}", "2:10: expected expression, found `]`"),
            ("#[path(foo) bar] pub mod child;", "1:13: expected `]`, found `bar`"),
            ("#[path = 123]\nmod child;", "1:1: malformed `path` attribute input"),
            ("#[path = filename!()]\nmod child;", "1:1: malformed `path` attribute input"),
        ] {
            let error = super::blank_mod_decls(src, &cfg, &[]).unwrap_err();
            assert!(error.starts_with(diagnostic), "{error}");
        }
        let (_, modules) = super::blank_mod_decls(
            "#[cfg(any())] mod hidden { #[path*] mod child; }",
            &cfg, &[],
        ).unwrap();
        assert!(modules.is_empty());
    }

    #[test]
    fn path_in_macro_input_is_available_to_the_matcher() {
        let input = r#"mod inner { discard!([#[path="absent.rs"] mod child;]); }"#;
        let (text, files) = super::blank_mod_decls(input, &Default::default(), &[]).unwrap();
        assert!(files.is_empty());
        assert_eq!(text, input);
        let direct = r#"enabled! { #[path = "native.rs"] mod imp; }"#;
        let (_, files) = super::blank_mod_decls(direct, &Default::default(), &[]).unwrap();
        assert_eq!(files[0].path_attr.as_deref(), Some("native.rs"));
        let active = r#"cfg_if! { if #[cfg(all())] { #[path="active.rs"] mod child; } }"#;
        let (_, files) = super::blank_mod_decls(active, &Default::default(), &[]).unwrap();
        assert_eq!(files[0].path_attr.as_deref(), Some("active.rs"));
    }

    #[test]
    fn cfg_metavariable_keeps_module_until_expansion() {
        let main = "mod inner { macro_rules! declare { ($p:meta) => { #[cfg($p)] mod child; }; } declare!(all()); } fn main() {}";
        let dir = tmp_crate("cfg_macro_meta", &[("main.rs", main), ("inner/child.rs", "pub fn expanded_child() {}")]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        assert!(src.contains("expanded_child"), "{src}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file module keeps its privacy where its file goes in: `mod a;` and `pub(self) mod b;` are `pub(self) mod`,
    /// `pub mod c;` and `pub(crate) mod e;` are `pub mod` (review of #147)
    #[test]
    fn file_modules_keep_their_privacy() {
        let dir = tmp_crate("mod_privacy", &[("main.rs", "mod a;\npub(self) mod b;\npub mod c;\npub(crate) mod e;\nfn main() {}\n"), ("a.rs", ""), ("b.rs", ""), ("c.rs", ""), ("e.rs", "")]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        for (m, v) in [("a", "pub(self)"), ("b", "pub(self)"), ("c", "pub"), ("e", "pub")] {
            assert!(src.contains(&format!("{v} mod {m} {{")), "{m}: {src}");
        }
    }

    /// The hoisted declaration goes with its visibility: `macro_rules! declare { () => { pub mod child; } }` left
    /// `pub` in the macro's body (`pub pub mod child` once expanded)
    #[test]
    fn hoisted_mod_takes_its_visibility() {
        let dir = tmp_crate("hoist_pub", &[("main.rs", "macro_rules! declare { () => { pub mod child; } }\ndeclare!();\nfn main() { child::f(); }\n"), ("child.rs", "pub fn f() {}\n")]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        let norm = src.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(norm.contains("macro_rules! declare { () => { } }"), "{norm}");
        assert!(norm.contains("pub fn f() {}"), "{norm}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only calls at the module's level (also inside other macros' arguments, as `cfg_if! { .. }`) put a module in
    /// the file: a call in a fn body declares it in that block, which zustc leaves as it was
    #[test]
    fn no_hoisting_from_fn_bodies() {
        let dir = tmp_crate("hoist_fn", &[
            ("main.rs", "macro_rules! declare { () => { mod child; } }\nmacro_rules! wrap { ($($t:tt)*) => { $($t)* }; }\nwrap! { declare!(); }\nfn f() { declare!(); }\nfn main() {}\n"),
            ("child.rs", "pub const C: u8 = 1;\n"),
        ]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        assert_eq!(src.matches("pub const C: u8 = 1;").count(), 1, "{src}");
        let dir2 = tmp_crate("hoist_fn_only", &[
            ("main.rs", "macro_rules! declare { () => { mod child; } }\nfn f() { declare!(); }\nfn main() {}\n"),
            ("child.rs", "pub const C: u8 = 1;\n"),
        ]);
        let (src2, _) = super::load_crate(&dir2.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        assert!(!src2.contains("pub const C: u8 = 1;"), "{src2}");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    /// A module declared by a macro that another invoked macro calls is read too: `outer!()` calls `inner!()`,
    /// whose body declares `mod child;`
    #[test]
    fn hoisting_follows_nested_macro_calls() {
        let dir = tmp_crate("hoist_nested", &[
            ("main.rs", "macro_rules! inner { () => { mod child; } }\nmacro_rules! outer { () => { inner!(); } }\nouter!();\nfn main() {}\n"),
            ("child.rs", "pub const C: u8 = 1;\n"),
        ]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        assert!(src.contains("pub const C: u8 = 1;"), "{src}");
        assert!(!src.contains("mod child;"), "{src}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_modules_from_nested_macro_metavariables() {
        let main = r#"
macro_rules! bindings {
    ($name:ident) => {
        mod $name;
        use $name::VALUE;
    };
}
macro_rules! platform {
    ($enabled:meta, $name:ident) => {
        #[cfg($enabled)]
        bindings!($name);
    };
}
platform!(any(), missing);
platform!(
    all(),
    supplied
);
fn main() {}
"#;
        let dir = tmp_crate("nested_file_module_meta", &[
            ("main.rs", main),
            ("supplied.rs", "pub const VALUE: u8 = 42;\n"),
        ]);
        let (src, map) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        assert!(src.contains("pub const VALUE: u8 = 42"), "{src}");
        assert!(src.contains("mod $name;"), "{src}");
        let main_line = 1 + super::line_count(&src[..src.find("fn main").unwrap()]);
        let original_main_line = 1 + super::line_count(&main[..main.find("fn main").unwrap()]);
        assert_eq!(map.locate(main_line), ("src/main.rs", original_main_line));
        let definition = 1 + super::line_count(&src[..src.find("pub const VALUE: u8 = 42").unwrap()]);
        assert_eq!(map.locate(definition), ("src/supplied.rs", 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Loads main.rs beside the modules a, b (`V` of each) and gives the expanded text without its spaces
    fn expand_beside_modules(tag: &str, main: &str) -> Result<String, String> {
        let dir = tmp_crate(tag, &[("main.rs", main), ("a.rs", "pub const V: u8 = 1;\n"), ("b.rs", "pub const V: u8 = 2;\n")]);
        let loaded = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default());
        let _ = std::fs::remove_dir_all(&dir);
        let (source, map) = loaded?;
        let line = 1 + super::line_count(&source[..source.find("fn main").unwrap()]);
        assert_eq!(map.locate(line), ("src/main.rs", 1 + super::line_count(&main[..main.find("fn main").unwrap()])));
        let expanded = crate::macros::expand(&source)?.unwrap_or(source);
        Ok(expanded.split_whitespace().collect())
    }

    #[test]
    fn a_macro_that_matches_a_module_declaration_gets_it_as_written() {
        // (pest's unicode tables: the declaration goes through two macros, beside other items)
        let text = expand_beside_modules("macro_mod_arguments", r#"
macro_rules! one {
    ($module:ident, $names:ident, [$($p:ident,)*]) => {
        #[allow(unused)]
        mod $module;
        static $names: &[&str] = &[$(stringify!($p),)*];
    };
}
macro_rules! all {
    ($(mod $module:ident; static $names:ident = [$($p:ident,)*];)*) => { $(one!($module, $names, [$($p,)*]);)* };
    ($(mod $module:ident; static $names:ident = [$(($_n:tt, $p:ident),)*];)*) => { $(one!($module, $names, [$($p,)*]);)* };
}
all! {
    mod a;
    static A = [("x", X),];
    mod b;
    static B = [];
}
fn main() {}
"#).unwrap();
        for part in ["moda{pubconstV:u8=1;}", "modb{pubconstV:u8=2;}", "staticA", "staticB"] {
            assert_eq!(text.matches(part).count(), 1, "{part}: {text}");
        }
        assert!(!text.contains("moda;") && !text.contains("modb;"), "{text}");

        // (attributes and a visibility by variables, repeated; and a macro of another module in scope)
        let text = expand_beside_modules("macro_mod_repeated", r#"
#[macro_use] mod a;
macro_rules! mods {
    ($($(#[$attr:meta])* $vis:vis mod $m:ident;)*) => { $($(#[$attr])* $vis mod $m;)* fn after() {} };
}
mods! {
    #[allow(unused)] pub mod b;
}
fn main() {}
"#).unwrap();
        assert!(text.contains("pubmodb{pubconstV:u8=2;}") && text.contains("fnafter()"), "{text}");
        assert!(!text.contains("allow"), "{text}");

        // (the name only: no file is looked for)
        let text = expand_beside_modules("macro_mod_name", r#"
macro_rules! name { (mod $m:ident;) => { const NAME: &str = stringify!($m); }; }
name! { mod nowhere; }
fn main() {}
"#).unwrap();
        assert!(text.contains("constNAME") && !text.contains("modnowhere"), "{text}");
    }

    #[test]
    fn a_macro_that_takes_items_gets_the_module_read() {
        let text = expand_beside_modules("macro_mod_items", r#"
macro_rules! items { ($($i:item)*) => { $($i)* }; }
macro_rules! other { (mod $m:ident = $n:ident;) => { mod $m; fn $n() {} }; ($i:item) => { $i }; }
items! { mod a; fn after() {} }
other! { mod b; }
fn main() {}
"#).unwrap();
        assert!(text.contains("moda{pubconstV:u8=1;}") && text.contains("modb{pubconstV:u8=2;}"), "{text}");
        let error = expand_beside_modules("macro_mod_missing", r#"
macro_rules! load { (mod $m:ident; $n:ident) => { mod $m; fn $n() {} }; }
load! { mod nowhere; after }
fn main() {}
"#).unwrap_err();
        assert!(error.contains("file not found for module `nowhere`"), "{error}");
    }

    #[test]
    fn mixed_macro_output_is_left_for_ordinary_expansion() {
        let main = r#"
macro_rules! load {
    ($name:ident) => {
        mod $name;
        macro_rules! value {
            () => { $name::VALUE };
        }
        const COLUMN: u32 = column!();
        const MODULE: &str = module_path!();
    };
}
    load!(supplied);
fn main() { println!("{} {}", value!(), COLUMN); }
"#;
        assert!(crate::macros::expand_file_module_calls(main, &Default::default()).is_none());
    }

    #[test]
    fn file_module_macro_keeps_following_tokens_at_their_columns() {
        let invocation = "load!(supplied); const COLUMN: u32 = column!();";
        let main = format!("macro_rules! load {{ ($name:ident) => {{ mod $name; }} }}\n{invocation}\n");
        let dir = tmp_crate("file_module_macro_columns", &[
            ("main.rs", &main),
            ("supplied.rs", "pub const VALUE: u8 = 42;\n"),
        ]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        let line = src.lines().find(|line| line.contains("const COLUMN")).unwrap();
        assert_eq!(line.find("column!()"), invocation.find("column!()"), "{src}");
        assert!(src.contains("pub const VALUE: u8 = 42"), "{src}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_module_macro_sees_preceding_generated_macros() {
        let main = r#"
macro_rules! setup { () => { macro_rules! expose { ($module:ident) => { pub use $module::VALUE; }; } }; }
macro_rules! load { ($name:ident) => { mod $name; expose!($name); }; }
setup!();
load!(supplied);
"#;
        let dir = tmp_crate("file_module_macro_scope", &[
            ("main.rs", main),
            ("supplied.rs", "pub const VALUE: u8 = 42;\n"),
        ]);
        let (src, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &crate::cfg::CfgSet::default()).unwrap();
        let norm = src.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(norm.contains("pub use supplied :: VALUE"), "{norm}");
        assert!(norm.contains("pub const VALUE: u8 = 42"), "{norm}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_module_discovery_defers_to_macro_use_imports() {
        for attribute in ["macro_use", "r#macro_use", "cfg_attr(all(), r#macro_use)"] {
            let main = format!("#[{attribute}] mod helpers;\nmacro_rules! load {{ ($name:ident) => {{ mod $name; export!($name); }}; }}\nload!(supplied);\n");
            assert!(crate::macros::expand_file_module_calls(&main, &Default::default()).is_none(), "{attribute}");
        }
    }

    #[test]
    fn outlined_macro_use_keeps_the_local_macro_ahead_of_dependency_names() {
        let cfg = crate::cfg::CfgSet::default();
        for attr in [
            "r#macro_use /* import the local macro */",
            "cfg_attr(all(), macro_use, allow(unused_macros))",
            "cfg_attr(all(), macro_use,)",
            "cfg_attr(all(), cfg(all()), macro_use, allow(unused_macros))",
        ] {
            let main = format!("#[{attr}] mod local;\nfn main() {{ let value = report!(); }}\n");
            let dir = tmp_crate("outlined_macro_shadow", &[
                ("main.rs", &main),
                ("local.rs", "macro_rules! report { () => { 42u32 }; }"),
            ]);
            let (source, _) = super::load_crate(&dir.join("main.rs"), "main.rs", &cfg).unwrap();
            let dependency = "macro_rules! report { () => { 81u32 }; }";
            let source = format!("pub mod app {{ {source} }}{} {dependency}", crate::macros::DEP_MACROS_MARKER);
            let expanded = crate::macros::expand_with_crate_root(&source, Some(&cfg), &[], Some("app")).unwrap().unwrap();
            assert!(expanded.contains("42u32"), "{attr}: {expanded}");
            assert!(!expanded.contains("81u32"), "{attr}: {expanded}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn inline_raw_macro_use_keeps_the_local_macro_in_scope() {
        let source = format!(
            "pub mod app {{ #[r#macro_use] mod local {{ macro_rules! report {{ () => {{ 42u32 }}; }} }}\n             fn main() {{ let value = report!(); }} }}{} macro_rules! report {{ () => {{ 81u32 }}; }}",
            crate::macros::DEP_MACROS_MARKER,
        );
        let expanded = crate::macros::expand_with_crate_root(&source, None, &[], Some("app")).unwrap().unwrap();
        assert!(expanded.contains("42u32"), "{expanded}");
        assert!(!expanded.contains("81u32"), "{expanded}");
    }

    /// A line below `#[macro_use] mod m;` maps back to its own line of the file: the module's body is put in place
    /// of the declaration, and the lines after it go on from the declaration's line (tests/ui
    /// macros/cross-file-errors.rs reports at the invocation, line 5)
    #[test]
    fn macro_use_module_keeps_lines() {
        let dir = std::env::temp_dir().join(format!("srcmap_macro_use_lines_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rs"), "#[macro_use]\nmod underscore;\n\nfn main() {\n    underscore!();\n}\n").unwrap();
        std::fs::write(dir.join("underscore.rs"), "// a\n// b\n// c\nmacro_rules! underscore {\n    () => (\n        _\n    )\n}\n").unwrap();
        let cfg = crate::cfg::CfgSet::default();
        let (src, map) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap();
        let line = 1 + src[..src.find("underscore!();").unwrap()].matches('\n').count() as u32;
        assert_eq!(map.locate(line), ("src/main.rs", 5), "{:?}\n{src}", map.segs);
        let def = 1 + src[..src.find("macro_rules!").unwrap()].matches('\n').count() as u32;
        assert_eq!(map.locate(def), ("src/underscore.rs", 4), "{:?}", map.segs);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A macro defined and invoked inside an inline `#[path]` module declares its `mod x;` in that module, beside
    /// the module's directory (tests/ui modules/mod_dir_path.rs: `#[path = "auxiliary"] mod bar { macro_rules! m {
    /// () => { mod two_macros_2; } } m!(); }`)
    #[test]
    fn mod_decl_in_macro_inside_inline_module() {
        let dir = std::env::temp_dir().join(format!("srcmap_inline_macro_mod_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("auxiliary")).unwrap();
        std::fs::write(
            dir.join("main.rs"),
            "fn main() {\n    #[path = \"auxiliary\"]\n    mod bar {\n        macro_rules! m { () => { mod two; } }\n        m!();\n    }\n}\n",
        )
        .unwrap();
        std::fs::write(dir.join("auxiliary/two.rs"), "pub const TWO: u8 = 2;\n").unwrap();
        let cfg = crate::cfg::CfgSet::default();
        let r = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg);
        assert!(r.is_ok(), "{:?}", r.err());
        assert!(r.unwrap().0.contains("pub const TWO: u8 = 2;"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `#[path]` module inside a fn body is relative to the directory of the file, as at the top level: a block
    /// is not a module and adds no directory (getrandom 0.4's backends/rdrand.rs has
    /// `fn is_rdrand_good() { #[path = "../utils/lazy_bool.rs"] mod lazy; .. }`, which is src/utils/lazy_bool.rs)
    #[test]
    fn path_mod_inside_fn_body() {
        let dir = std::env::temp_dir().join(format!("srcmap_fn_path_mod_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("backends")).unwrap();
        std::fs::create_dir_all(dir.join("utils")).unwrap();
        std::fs::write(dir.join("lib.rs"), "mod backends;\n").unwrap();
        std::fs::write(dir.join("backends.rs"), "mod rdrand;\n").unwrap();
        std::fs::write(
            dir.join("backends/rdrand.rs"),
            "fn good() -> bool {\n    #[path = \"../utils/lazy_bool.rs\"]\n    mod lazy;\n    lazy::YES\n}\n",
        )
        .unwrap();
        std::fs::write(dir.join("utils/lazy_bool.rs"), "pub const YES: bool = true;\n").unwrap();
        let cfg = crate::cfg::CfgSet::default();
        let r = super::load_crate(&dir.join("lib.rs"), "src/lib.rs", &cfg);
        assert!(r.is_ok(), "{:?}", r.err());
        assert!(r.unwrap().0.contains("pub const YES: bool = true;"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// E0583: `mod name;` with no file, at the declaration's line (the first `mod name` of the text followed by `;`)
#[cold]
fn mod_not_found(display: &str, src: &str, name: &str) -> String {
    let pat = format!("mod {name}");
    // (a declaration at a line's start, past `pub` / `unsafe` only: not one in a block, which rustc reports
    // otherwise, nor `extern "C" mod x;`)
    let line = src.match_indices(&pat).find_map(|(i, _)| {
        let ls = src[..i].rfind('\n').map_or(0, |k| k + 1);
        let prefix = &src[ls..i];
        let prefix_ok = prefix.split_whitespace().all(|w| w == "unsafe" || w.starts_with("pub")) && !prefix.starts_with(char::is_whitespace);
        let after = src[i + pat.len()..].trim_start();
        (prefix_ok && after.starts_with(';')).then(|| 1 + src[..i].matches('\n').count())
    });
    // (`extern "C" mod foo;`: rustc's parse error at the `mod`, an ABI is followed by `{` or `fn`)
    let ext = src.match_indices(&pat).find(|&(i, _)| {
        let ls = src[..i].rfind('\n').map_or(0, |k| k + 1);
        src[ls..i].trim_start().starts_with("extern ") && src[i + pat.len()..].trim_start().starts_with(';')
    });
    if let Some((i, _)) = ext {
        let ls = src[..i].rfind('\n').map_or(0, |k| k + 1);
        return format!("{display}:{}:{}: expected `{{`, found keyword `mod`", 1 + src[..i].matches('\n').count(), src[ls..i].chars().count() + 1);
    }
    match line {
        Some(l) => format!("{display}:{l}:1: file not found for module `{name}` (E0583)"),
        None => format!("{display}: file not found for module `{name}`"),
    }
}

#[cfg(test)]
mod missing_mod_tests {
    /// E0583: a `mod x;` with no file is reported at the declaration's line (tests/ui error-codes/E0583.rs)
    #[test]
    fn file_not_found_at_the_declaration() {
        let dir = std::env::temp_dir().join(format!("srcmap_missing_mod_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rs"), "// a comment\nfn main() {}\n\nmod nowhere;\n").unwrap();
        let cfg = crate::cfg::CfgSet::default();
        let e = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap_err();
        assert_eq!(e, "src/main.rs:4:1: file not found for module `nowhere` (E0583)");
        std::fs::write(dir.join("present.rs"), "pub struct Present;\n").unwrap();
        std::fs::write(dir.join("main.rs"), "fn main() {\n    mod present;\n}\n").unwrap();
        let e = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap_err();
        assert_eq!(e, format!("src/main.rs:2:5: {}", super::BLOCK_FILE_MODULE));
        // (after an ABI: rustc's parse error at the `mod`)
        std::fs::write(dir.join("main.rs"), "fn main() {}\nextern \"C\" mod nowhere;\n").unwrap();
        let e = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap_err();
        assert_eq!(e, "src/main.rs:2:12: expected `{`, found keyword `mod`");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The overlay's texts are read in place of the files', a module's too, and are not kept in the map
    #[test]
    fn overlay_texts() {
        let dir = std::env::temp_dir().join(format!("srcmap_overlay_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rs"), "mod a;\nfn main() {}\n").unwrap();
        std::fs::write(dir.join("a.rs"), "pub fn on_disk() {}\n").unwrap();
        let cfg = crate::cfg::CfgSet::default();
        let ov = vec![(dir.join("a.rs"), "pub fn unsaved() {}\n".to_string())];
        let (text, map) = super::load_crate_overlay(&dir.join("main.rs"), "src/main.rs", &cfg, &ov).unwrap();
        assert!(text.contains("unsaved") && !text.contains("on_disk"), "{text}");
        assert!(map.overlay.is_empty());
        assert_eq!(map.files, ["src/main.rs", "src/a.rs"]);
        let (text, _) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap();
        assert!(text.contains("on_disk"), "{text}");
        // (and a file `include!` / `include_str!` reads)
        std::fs::write(dir.join("main.rs"), "include!(\"inc.rs\");\nconst S: &str = include_str!(\"s.txt\");\nfn main() {}\n").unwrap();
        std::fs::write(dir.join("inc.rs"), "pub fn inc_on_disk() {}\n").unwrap();
        std::fs::write(dir.join("s.txt"), "disk text").unwrap();
        let ov = vec![(dir.join("inc.rs"), "pub fn inc_unsaved() {}\n".to_string()), (dir.join("s.txt"), "unsaved text".to_string())];
        let (text, _) = super::load_crate_overlay(&dir.join("main.rs"), "src/main.rs", &cfg, &ov).unwrap();
        assert!(text.contains("inc_unsaved") && !text.contains("inc_on_disk"), "{text}");
        assert!(text.contains("unsaved text") && !text.contains("disk text"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The code `include!` puts in a file (the root's, a module's, and one the included code includes) is at its
    /// files' lines, named as a module's file is, after the modules' files; the lines after it are the including file's
    #[test]
    fn included_code_at_its_files_lines() {
        let dir = std::env::temp_dir().join(format!("srcmap_include_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("inc")).unwrap();
        std::fs::write(dir.join("main.rs"), "// one\ninclude!(\"consts.rs\");\nmod sub;\nfn main() {}\n").unwrap();
        std::fs::write(dir.join("consts.rs"), "pub const A: u32 = 1;\n// two\n// three\n").unwrap();
        std::fs::write(dir.join("sub.rs"), "include!(\"inc/x.rs\");\npub fn s() {}\n").unwrap();
        std::fs::write(dir.join("inc/x.rs"), "// x\ninclude!(\"y.rs\");\npub fn x() {}\n").unwrap();
        std::fs::write(dir.join("inc/y.rs"), "pub fn y() {}\n").unwrap();
        let cfg = crate::cfg::CfgSet::default();
        let (text, map) = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap();
        let line_of = |needle: &str| 1 + text[..text.find(needle).unwrap()].matches('\n').count() as u32;
        assert_eq!(map.files, ["src/main.rs", "src/sub.rs", "src/consts.rs", "src/inc/x.rs", "src/inc/y.rs"]);
        assert_eq!(map.included_code, [dir.join("consts.rs"), dir.join("inc/x.rs"), dir.join("inc/y.rs")]);
        assert!(map.pending_includes.is_empty());
        for (needle, want) in [
            ("// one", ("src/main.rs", 1)),
            ("pub const A", ("src/consts.rs", 1)),
            ("// three", ("src/consts.rs", 3)),
            ("fn main", ("src/main.rs", 4)),
            ("pub fn s", ("src/sub.rs", 2)),
            ("// x", ("src/inc/x.rs", 1)),
            ("pub fn y", ("src/inc/y.rs", 1)),
            ("pub fn x", ("src/inc/x.rs", 3)),
        ] {
            assert_eq!(map.locate(line_of(needle)), want, "{needle}\n{text}");
        }
        assert_eq!(map.root_to_combined(4), line_of("fn main"));
        assert_eq!(map.path_of(1), Some(dir.join("sub.rs").as_path()));
        assert_eq!(map.path_of(4), Some(dir.join("inc/y.rs").as_path()));
        let names = map.source_files(true);
        assert!(names.iter().any(|(line, name)| *line == line_of("pub const A") && *name == dir.join("consts.rs").display().to_string()), "{names:?}");
        // (an error past the include: at the root's line)
        assert_eq!(map.relocate_err(&format!("{}:1: e", line_of("fn main"))), "src/main.rs:4:1: e");
        // (and one the loading finds: a `mod x;` with no file, after an include and in the included code)
        std::fs::write(dir.join("main.rs"), "include!(\"consts.rs\");\nmod nowhere;\nfn main() {}\n").unwrap();
        let e = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap_err();
        assert_eq!(e, "src/main.rs:2:1: file not found for module `nowhere` (E0583)");
        std::fs::write(dir.join("consts.rs"), "// one\nmod nowhere;\n").unwrap();
        std::fs::write(dir.join("main.rs"), "// main\ninclude!(\"consts.rs\");\nfn main() {}\n").unwrap();
        let e = super::load_crate(&dir.join("main.rs"), "src/main.rs", &cfg).unwrap_err();
        assert_eq!(e, "src/consts.rs:2:1: file not found for module `nowhere` (E0583)");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A module's name as its file and directory are named: `mod r#ref;` is in `ref.rs` (zerocopy, #374)
fn fs_name(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

#[path = "srcmap_penc.rs"]
mod penc_impl;
