//! Resume a release binary's analysis after equal-width edits to literals
//! in function bodies. Keep the program and its declaration-only lookups
//! together. Preparation, item splitting, inlining and function checks still
//! see the current source and the ordinary full body fingerprints.
use super::*;
use crate::penc::{PEnc, PRd};
use crate::key::text_key;
use std::path::{Path, PathBuf};

const LIMIT: usize = 64 << 20;
const MAX_LOCAL: usize = 128 << 10;

pub(super) struct Snapshot {
    file: PathBuf,
    key: Key,
    raw: String,
    prepared: String,
}

pub(super) struct State {
    pub prog: Program,
    pub assoc_keys: (Key, Vec<Key>),
    pub item_cols: Vec<u32>,
    pub parsed: usize,
    pub used: Vec<Key>,
    pub trait_import_scope_key: Option<Key>,
    pub trait_scope_item_base: Option<Key>,
    pub blanket_scope_cache: Option<(Key, u32, usize)>,
    pub cache_numeric_from_scopes: bool,
    pub os_string_ext_scope_key: Option<Key>,
    pub must_use_key: Option<Key>,
    pub imported_variant_keys: FxMap<String, Key>,
    pub refs: Vec<Vec<u32>>,
    pub srefs: Vec<Vec<u32>>,
    pub crefs: Vec<Vec<u32>>,
}

fn own(source: &str, n: usize) -> &str {
    &source[..source.match_indices('\n').nth(n - 1).map_or(source.len(), |(i, _)| i)]
}

fn enabled(s: &Session) -> bool {
    s.opts.opt && !s.checking && !s.opts.no_cache && !s.opts.prefer_minclif && !s.opts.test
        && !s.record_types && !s.opts.target.is_wasm()
        && s.opts.module_writer.is_none() && s.ctx.lib.is_none()
        && std::env::var_os("ZUSTC_NO_BODY_CACHE").is_none()
        && std::env::var_os("ZUSTC_NO_PROG_CACHE").is_none()
        && std::env::var_os("ZUSTC_DEP_PART_VERIFY").is_none()
}

pub(super) fn prefer(s: &Session, path: &Path) -> bool {
    enabled(s) && path.with_extension("bprog").is_file()
}

// The full declaration pass uses a few textual probes even inside
// literals. Do not reuse a decision that the edited text can change.
fn probes(h: &mut KeyHasher, text: &str) {
    for word in ["Deref", "TryInto", "use", "trait", "fn ", "mod ", "future", "warnings", "deprecated"] {
        h.add(&text.contains(word));
    }
}

impl Snapshot {
    pub fn new(s: &Session, raw: &str, src: &str, items: &[SrcItem], user: usize, macro_key: Key) -> Option<Self> {
        let ctx = &s.ctx;
        if !enabled(s) || ctx.own_lines == 0 || ctx.dep_ranges.is_empty() || ctx.test_harness
            || ctx.bodies_dropped != 0 || ctx.map.volatile || ctx.map.cfg_err.is_some()
            || !ctx.map.included.is_empty() || !ctx.map.pending_includes.is_empty() || !ctx.map.included_code.is_empty()
        {
            return None;
        }
        let file = s.prog_path.as_ref()?.with_extension("bprog");
        let n = ctx.own_lines as usize;
        let part = own(raw, n);
        let end = items[..user].iter().take_while(|it| it.line <= n).last()?.end;
        if part.len() > MAX_LOCAL || end > MAX_LOCAL { return None; }
        let mut h = KeyHasher::new();
        h.add("prepared declarations 2");
        h.add(&s.chk_file_key());
        h.add(&s.opts.target.id());
        h.add(&(part.len(), end));
        h.add(&user);
        h.add(&macro_key);
        h.add(&ctx.dep_ranges);
        h.add(&ctx.dep_editions);
        h.add(&ctx.dep_fps);
        h.add(&ctx.editable_deps);
        h.add(&ctx.own_lines);
        h.add(&ctx.deps);
        h.add(&ctx.externs);
        h.add(&ctx.env);
        h.add(&ctx.all_lints_capped);
        h.add(&ctx.standalone_path);
        h.add(&ctx.written);
        let mut map = vec![];
        ctx.map.penc(&mut map);
        h.add(&text_key(&map));
        h.add(&text_key(&raw.as_bytes()[part.len()..]));
        h.add(&text_key(&src.as_bytes()[end..]));
        probes(&mut h, part);
        probes(&mut h, &src[..end]);
        let scope = s.sel.prep.module_scope_source.as_ref();
        h.add(&scope.is_some());
        if let Some(scope) = scope {
            if own(&scope.source, n) != part { return None; }
            for it in &items[..user] {
                h.add(&scope.original_offset(it.start));
            }
        }
        for it in items {
            h.add(&(it.start, it.end, it.line));
        }
        Some(Self { file, key: h.finish(), raw: part.to_owned(), prepared: src[..end].to_owned() })
    }

    // Require the same edits in both directions through preparation. At
    // most eight changed tokens can require a pair of summary parses.
    fn verify(&self, s: &Session, items: &[SrcItem], raw: &str, prepared: &str) -> Option<usize> {
        if raw == self.raw && prepared == self.prepared { return Some(0); }
        let edits = crate::prep_spec::body_edits(raw, &self.raw)?;
        let made = crate::prep_spec::body_edits(prepared, &self.prepared)?;
        if edits.len() != made.len() { return None; }
        let mut parsed = 0;
        let mut checked = None;
        for ((lo, hi), (a, b)) in edits.into_iter().zip(made) {
            if prepared.get(a..b)? != raw.get(lo..hi)? || self.prepared.get(a..b)? != self.raw.get(lo..hi)? {
                return None;
            }
            if let Some(scope) = &s.sel.prep.module_scope_source {
                if scope.original_offset(a) != lo || scope.original_offset(b - 1) != hi - 1 { return None; }
            } else if a != lo { return None; }
            let i = items.partition_point(|it| it.end <= a);
            let item = items.get(i)?;
            if item.kind != ItemKind::Normal || item.start > a || item.end < b { return None; }
            if checked == Some(i) { continue; }
            let declaration = |src: &str| {
                let summary = crate::ast_summary::parse_and_summarize(src, item, None).ok()?;
                if summary.fns.len() != 1 || !summary.structs.is_empty() || !summary.enums.is_empty() || !summary.unions.is_empty() {
                    return None;
                }
                let mut bytes = Vec::new();
                summary.encode(&mut bytes);
                Some(bytes)
            };
            if declaration(prepared)? != declaration(&self.prepared)? { return None; }
            checked = Some(i);
            parsed += 2;
        }
        Some(parsed)
    }

    pub fn read(&self, s: &Session, items: &[SrcItem]) -> Option<State> {
        if std::fs::metadata(&self.file).ok()?.len() > LIMIT as u64 { return None; }
        let bytes = std::fs::read(&self.file).ok()?;
        let (payload, sum) = bytes.split_at_checked(bytes.len().checked_sub(16)?)?;
        let payload = payload.strip_prefix(&self.key.to_le_bytes())?;
        if sum != text_key(payload).to_le_bytes() { return None; }
        let mut r = PRd::new(payload);
        let raw = std::str::from_utf8(r.take(self.raw.len())?).ok()?;
        let prepared = std::str::from_utf8(r.take(self.prepared.len())?).ok()?;
        let parsed = self.verify(s, items, raw, prepared)?;
        let data = crate::cache_codec::unpack(&payload[self.raw.len() + self.prepared.len()..], LIMIT)?;
        let mut r = PRd::new(&data);
        let mut prog = Program::pdec(&mut r)?;
        prog.refresh_import_sources(raw, &self.raw)?;
        let result = State {
            prog,
            assoc_keys: PEnc::pdec(&mut r)?,
            item_cols: PEnc::pdec(&mut r)?,
            parsed,
            used: PEnc::pdec(&mut r)?,
            trait_import_scope_key: PEnc::pdec(&mut r)?,
            trait_scope_item_base: PEnc::pdec(&mut r)?,
            blanket_scope_cache: PEnc::pdec(&mut r)?,
            cache_numeric_from_scopes: PEnc::pdec(&mut r)?,
            os_string_ext_scope_key: PEnc::pdec(&mut r)?,
            must_use_key: PEnc::pdec(&mut r)?,
            imported_variant_keys: PEnc::pdec(&mut r)?,
            refs: PEnc::pdec(&mut r)?,
            srefs: PEnc::pdec(&mut r)?,
            crefs: PEnc::pdec(&mut r)?,
        };
        if !r.at_end() { return None; }
        if std::env::var_os("ZUSTC_PROG_CACHE_LOG").is_some() {
            eprintln!("program: restored body snapshot");
        }
        Some(result)
    }

    pub fn capture(self, s: &Session, a: &Analysis) -> Option<Box<Write>> {
        if a.late_err.is_some() || !a.item_region_errors.is_empty() || !a.wasm_exports.is_empty() { return None; }
        let mut bytes = Vec::with_capacity(1 << 20);
        a.prog.penc(&mut bytes);
        a.assoc_keys.penc(&mut bytes);
        a.item_cols.penc(&mut bytes);
        s.used.iter().copied().collect::<Vec<_>>().penc(&mut bytes);
        a.trait_import_scope_key.penc(&mut bytes);
        a.trait_scope_item_base.penc(&mut bytes);
        a.blanket_scope_cache.penc(&mut bytes);
        a.cache_numeric_from_scopes.penc(&mut bytes);
        a.os_string_ext_scope_key.penc(&mut bytes);
        a.must_use_key.penc(&mut bytes);
        a.imported_variant_keys.penc(&mut bytes);
        a.refs.penc(&mut bytes);
        a.srefs.penc(&mut bytes);
        a.crefs.penc(&mut bytes);
        (bytes.len() <= LIMIT).then(|| Box::new(Write(self, bytes)))
    }
}

pub(super) struct Write(Snapshot, Vec<u8>);

impl Write {
    pub fn publish(self, s: &mut Session) {
        let Write(snapshot, bytes) = self;
        s.write_aside(snapshot.file, move || {
            let mut out = Vec::new();
            out.extend_from_slice(&snapshot.key.to_le_bytes());
            out.extend_from_slice(snapshot.raw.as_bytes());
            out.extend_from_slice(snapshot.prepared.as_bytes());
            crate::cache_codec::pack_bodies(&mut out, &bytes);
            let sum = text_key(&out[16..]);
            out.extend_from_slice(&sum.to_le_bytes());
            out
        });
    }
}
