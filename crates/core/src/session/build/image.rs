//! Re-emit an ordinary native object after a verified edit of one function.
//! Keep program and instance identifiers local to the snapshot. The normal
//! per-item cache still uses names that survive unrelated interface edits.
use super::*;
use crate::penc::{PEnc, PRd, put_var};
use crate::key::text_key;
use std::path::Path;

const MAGIC: &[u8] = b"zust-body-1\n";
const HEADER: usize = MAGIC.len() + 16 + 4;
const MAX: usize = 32 << 20;

#[derive(Default)]
pub(super) struct Pending(Option<Vec<u8>>);

pub(super) enum Layout<'a> {
    Capture(Option<&'a mut Pending>),
    Restore(Vec<u32>, Vec<u32>, FxMap<u32, u32>, FxSet<u32>),
}

impl Layout<'_> {
    /// Only keep a previous coalescing when every member of every
    /// equivalence class is unchanged, and the reachable set is identical.
    /// Calls out of a class to an edited singleton keep the same target ID.
    pub(super) fn order(self, ids: Vec<u32>, fold: impl FnOnce(Vec<u32>) -> (Vec<u32>, FxMap<u32, u32>)) -> (Vec<u32>, FxMap<u32, u32>) {
        match self {
            Layout::Restore(known, order, map, changed) => {
                if ids == known
                    && map.iter().all(|(a,b)| !changed.contains(a) && !changed.contains(b))
                {
                    return (order, map);
                }
                fold(ids)
            }
            Layout::Capture(pending) => {
                let Some(buf) = pending.and_then(|p| p.0.as_mut()) else { return fold(ids) };
                ids.penc(buf);
                let result = fold(ids);
                result.0.penc(buf);
                result.1.penc(buf);
                result
            }
        }
    }
}

impl Pending {
    pub(super) fn capture(&mut self, src: &str, a: &Analysis, insts: &Insts, live: &[u32], blobs: &FxMap<u32, Blob>, roots: &[u32], fix: &Vec<(u32, u32, i32)>) {
        self.0 = snapshot(src, a, insts, live, blobs, roots, fix);
    }

    pub(super) fn write(self, cache: &literals::Cache, root: &Path) {
        let Some(body) = self.0 else { return };
        let path = cache.path.with_extension("bodies");
        if root == path || body.len() > MAX - HEADER - 16 { return; }
        match path.symlink_metadata() {
            Ok(m) if m.is_file() && m.len() <= MAX as u64 => {
                use std::io::Read;
                let mut head = [0; MAGIC.len()];
                if std::fs::File::open(&path).and_then(|mut f| f.read_exact(&mut head)).is_err() || head != MAGIC {
                    return;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return,
        }
        // Keep the input length outside the compressed payload. Reject
        // replacements and deletions before reading the large tables.
        let mut bytes = Vec::with_capacity(body.len() / 3);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&cache.key.to_le_bytes());
        bytes.extend_from_slice(&body[..4]);
        crate::cache_codec::pack_bodies(&mut bytes, &body[4..]);
        let sum = text_key(&bytes);
        bytes.extend_from_slice(&sum.to_le_bytes());
        let _ = crate::fsw::write(&path, bytes);
    }
}

fn put(out: &mut Vec<u8>, data: &[u8]) {
    put_var(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn get<'a>(r: &mut PRd<'a>) -> Option<&'a [u8]> {
    let n = r.len()?;
    r.take(n)
}

fn snapshot(src: &str, a: &Analysis, insts: &Insts, live: &[u32], blobs: &FxMap<u32, Blob>, roots: &[u32], fix: &Vec<(u32, u32, i32)>) -> Option<Vec<u8>> {
    if src.len() > 2 << 20 || a.archive || !a.dep_ranges.is_empty() || a.prog.opt || !a.hoist_marks.is_empty() {
        return None;
    }
    let table = entry::record(src, a)?;
    let mut out = Vec::with_capacity(2 * src.len());
    out.extend_from_slice(&(src.len() as u32).to_le_bytes());
    put(&mut out, &table);
    fix.penc(&mut out);
    put(&mut out, a.src.as_bytes());
    a.prelude_line0.penc(&mut out);
    a.macro_spans.penc(&mut out);
    put_var(&mut out, a.items.len() as u64);
    for it in &a.items {
        it.kind.penc(&mut out);
        it.start.penc(&mut out);
        it.end.penc(&mut out);
        it.line.penc(&mut out);
    }
    a.item_cols.penc(&mut out);
    a.prog.penc(&mut out);
    insts.save_instances(&mut out)?;
    live.to_vec().penc(&mut out);
    roots.to_vec().penc(&mut out);
    put_var(&mut out, blobs.len() as u64);
    let mut temp = Vec::new();
    let emitted = a.inl.emitted_literals.lock().unwrap();
    for (&id, b) in blobs {
        if b.code_ref.is_some() { return None; }
        id.penc(&mut out);
        let sites: Vec<_> = emitted.get(&id).into_iter().flatten()
            .filter_map(|&(line, shift, pos)| (line == 0).then_some((shift, pos))).collect();
        sites.penc(&mut out);
        temp.clear();
        crate::build_cache::encode_local_blob(b, &a.prog, &mut temp);
        put(&mut out, &temp);
        if out.len() > MAX - 16 { return None; }
    }
    Some(out)
}

fn analysis(r: &mut PRd<'_>, opts: &Options, edit: &entry::Edit<'_>) -> Option<Analysis> {
    let text = std::str::from_utf8(get(r)?).ok()?;
    let mut prelude_line0 = usize::pdec(r)?;
    let mut macro_spans = Option::<crate::macro_spans::MacroSpans>::pdec(r)?;
    let n = r.len()?;
    let mut items = Vec::with_capacity(n);
    for _ in 0..n {
        let kind = ItemKind::pdec(r)?;
        let (start, end, line) = (usize::pdec(r)?, usize::pdec(r)?, usize::pdec(r)?);
        items.push(SrcItem { kind, start, end, line, hash: 0, def_hash: 0, shape: None, idents: vec![], float_literal: false });
    }
    let item_cols = Vec::pdec(r)?;
    let prog = Program::pdec(r)?;
    let it = items.get_mut(edit.item)?;
    let (header, _) = text.get(it.start..it.end)?.split_once('\n')?;
    let at = it.start + header.len() + 1;
    let mut src = String::with_capacity(text.len() + edit.text.len());
    src.push_str(&text[..at]);
    src.push_str(edit.text);
    src.push_str(&text[at..]);
    let lines = crate::newlines::count(edit.text.as_bytes());
    it.end += edit.text.len();
    if let Some(spans) = &mut macro_spans {
        spans.splice_edit(at, 0, edit.text.len(), at, it.line as u32, lines as i64);
    }
    for it in &mut items[edit.item + 1..] {
        it.start += edit.text.len();
        it.end += edit.text.len();
        it.line += lines;
    }
    if prelude_line0 > 0 { prelude_line0 += lines; }
    Some(Analysis {
        doc_table: Default::default(), archive: false, late_err: None, item_region_errors: vec![], iface_fp: 0, src, hoist_marks: vec![],
        macro_spans, macro_spans_key: 0, items, item_cols, prog, trait_import_scope_key: None,
        trait_scope_item_base: None, blanket_scope_cache: None, trait_scope_names: Default::default(),
        cache_numeric_from_scopes: false, os_string_ext_scope_key: None, must_use_key: None,
        imported_variant_keys: Default::default(), refs: vec![], scoped_associated: Default::default(),
        group_keys: Default::default(), scoped_group_keys: Default::default(), srefs: vec![], crefs: vec![],
        n_parsed: 1, ext_items: vec![false; n], inl: Default::default(), cl: opts.backend, backend_id: opts.backend_id(),
        target: opts.target, wasm_exports: Default::default(), prelude_line0, dep_ranges: vec![],
        asts: Default::default(), encl: Default::default(), sig_keys: Default::default(), aliases_key: Default::default(),
        reflection_key: Default::default(), assoc_keys: (0, vec![]),
    })
}

fn move_lines(blob: &mut Blob, to: Option<u32>, slots: &[(u32, usize)]) -> Option<()> {
    let (from, to) = (blob.line_base?, to?);
    if slots.is_empty() || to < from { return None; }
    for &(shift, at) in slots {
        let raw = blob.code.get_mut(at..at.checked_add(4)?)?;
        let old = u32::from_le_bytes((*raw).try_into().ok()?);
        if !matches!(shift, 0 | 16) || (old >> shift) < from { return None; }
        let moved = old.checked_add((to - from).checked_mul(1 << shift)?)?;
        if moved > i32::MAX as u32 { return None; }
        raw.copy_from_slice(&moved.to_le_bytes());
    }
    if !shift_trap_lines(blob, from, to) { return None; }
    blob.line_base = Some(to);
    blob.trap_base = None;
    Some(())
}

fn object(s: &mut Session, src: &str, cache: &literals::Cache) -> Option<Vec<u8>> {
    use std::io::Read;
    if std::env::var_os("ZUSTC_NO_STAMP").is_some() || s.prog_path.is_none() { return None; }
    let path = cache.path.with_extension("bodies");
    if !path.symlink_metadata().ok()?.is_file() { return None; }
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > MAX as u64 { return None; }
    let mut bytes = Vec::with_capacity(len as usize);
    bytes.resize(HEADER, 0);
    file.read_exact(&mut bytes).ok()?;
    let (key, old) = bytes.strip_prefix(MAGIC)?.split_at_checked(16)?;
    let old = u32::from_le_bytes(old.try_into().ok()?) as usize;
    if key != cache.key.to_le_bytes() || !(1..=2048).contains(&src.len().checked_sub(old)?) { return None; }
    file.take((MAX - HEADER) as u64).read_to_end(&mut bytes).ok()?;
    let (data, sum) = bytes.split_at_checked(bytes.len().checked_sub(16)?)?;
    if sum != text_key(data).to_le_bytes() { return None; }
    let body = crate::cache_codec::unpack(data.get(HEADER..)?, MAX)?;
    let mut r = PRd::new(&body);
    let edit = entry::insertion(get(&mut r)?, src, |_| true)?;
    // A build will typecheck the full edited function for all its
    // instances below. There is no need for a synthetic check session.
    let mut ctx = s.ctx.clone();
    ctx.map.colfix = Vec::pdec(&mut r)?;
    let a = analysis(&mut r, &s.opts, &edit)?;
    let lines = crate::newlines::count(edit.text.as_bytes()) as u32;
    for (line, _, _) in &mut ctx.map.colfix {
        if *line > a.items[edit.item].line as u32 { *line += lines; }
    }
    let insts = Mutex::new(Insts::load_instances(&a.prog, &mut r)?);
    let live = Vec::pdec(&mut r)?;
    let roots = Vec::pdec(&mut r)?;
    let n = r.len()?;
    let mut blobs = FxMap::default();
    blobs.reserve(n);
    let mut redo = Vec::new();
    let mut changed = false;
    let mut moved = FxSet::default();
    for _ in 0..n {
        let id = u32::pdec(&mut r)?;
        let slots = Vec::<(u32, usize)>::pdec(&mut r)?;
        let mut blob = crate::build_cache::decode_local_blob(get(&mut r)?, &a.prog, &insts)?;
        let g = insts.lock().unwrap();
        let base = g.body_of(id);
        let index = a.prog.item_of[base as usize].map(|i| i as usize);
        let lb = a.line_base_for(&g, id);
        if blob.line_base.is_some() && blob.line_base != lb || blob.trap_base.is_some() && blob.trap_base != lb {
            moved.insert(id);
        }
        if index == Some(edit.item) || blob.line_base.is_some() && blob.line_base != lb
            && move_lines(&mut blob, lb, &slots).is_none()
            || matches!((blob.trap_base, lb), (Some(from), Some(to)) if from != to && !shift_trap_lines(&mut blob, from, to))
        {
            moved.insert(id);
            changed |= index == Some(edit.item) && !a.prog.closures.contains_key(&base);
            redo.push(id);
        } else {
            blobs.insert(id, blob);
        }
    }
    let layout = Layout::Restore(Vec::pdec(&mut r)?, Vec::pdec(&mut r)?, FxMap::pdec(&mut r)?, moved);
    if !r.at_end() || !changed { return None; }
    redo.sort_unstable();
    for id in redo {
        let (blob, _) = compile_body(&a, &insts, id, &a.inl).ok()?;
        blobs.insert(id, blob);
    }
    let mut rounds = 0;
    let graph = loop {
        let functions = live.iter().copied().filter(|&id: &u32| {
            let sig = &a.prog.sigs[id as usize];
            sig.is_main || sig.export
        }).collect();
        let mut graph = ObjectGraph::default();
        let missing = graph.follow(&a, &ctx, &insts, &blobs, functions, roots.clone()).ok()?;
        if missing.is_empty() { break graph; }
        rounds += 1;
        if rounds > 8 { return None; }
        for id in missing {
            if insts.lock().unwrap().get(id).is_none() { return None; }
            blobs.insert(id, compile_id(&a, &insts, id).ok()?);
        }
    };
    check_unlinked(&a, &insts, &blobs).ok()?;
    let insts = insts.into_inner().ok()?;
    let (bytes, funcs, data) = emit_object(&a, &ctx, &insts, &live, &mut blobs, graph, (None, &roots, layout)).ok()?;
    s.drop_done((insts, blobs, funcs, data));
    s.drop_done(a);
    Some(bytes)
}

pub(super) fn update(s: &mut Session, src: &str, output: &Path, cache: &literals::Cache) -> Option<R<BuildReport>> {
    let obj = object(s, src, cache)?;
    Some(cache.link_object(&obj, &s.opts, output, "recompiled edited function"))
}
