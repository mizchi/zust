//! Re-emit an ordinary native object after a verified edit of one function.
//! Keep program and instance identifiers local to the snapshot. The normal
//! per-item cache still uses names that survive unrelated interface edits.
use super::*;
use crate::penc::{PEnc, PRd, put_var};
use crate::key::text_key;
use std::path::Path;

const MAGIC: &[u8] = b"zust-body-2\n";
const HEADER: usize = MAGIC.len() + 16 + 4;
const MAX: usize = 32 << 20;

#[derive(Default)]
pub(super) struct Pending(Option<(Vec<u8>, usize)>);

pub(super) enum Layout<'a> {
    Capture(Option<&'a mut Pending>),
    Restore(Vec<u32>, Vec<u32>, FxMap<u32, u32>, FxSet<u32>),
}

impl Layout<'_> {
    /// Keep the old equivalence classes only if every member is unchanged
    /// and all former instances are still reachable. An instance added by
    /// the edit has a fresh ID and is emitted separately. Calls out of a
    /// class to an edited singleton still have the same target ID.
    pub(super) fn order(self, ids: Vec<u32>, fold: impl FnOnce(Vec<u32>) -> (Vec<u32>, FxMap<u32, u32>)) -> (Vec<u32>, FxMap<u32, u32>) {
        match self {
            Layout::Restore(known, order, map, changed) => {
                if ids.starts_with(&known)
                    && map.iter().all(|(a, b)| !changed.contains(a) && !changed.contains(b))
                {
                    let mut order = order;
                    order.extend_from_slice(&ids[known.len()..]);
                    return (order, map);
                }
                fold(ids)
            }
            Layout::Capture(pending) => {
                let Some((buf, _)) = pending.and_then(|p| p.0.as_mut()) else { return fold(ids) };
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
    pub(super) fn capture(&mut self, src: &str, a: &Analysis, insts: &Insts, live: &[u32], blobs: &FxMap<u32, Blob>, roots: &[u32], ctx: &CrateCtx) {
        self.0 = snapshot(src, a, insts, live, blobs, roots, ctx);
    }

    pub(super) fn write(self, cache: &literals::Cache, root: &Path) {
        self.write_at(cache.path.with_extension("bodies"), cache.key, root, None)
    }

    pub(super) fn write_at(self, path: std::path::PathBuf, key: Key, root: &Path, session: Option<&mut Session>) {
        let Some((body, prefix)) = self.0 else { return };
        if root == path || body.len() > MAX - HEADER - 16 { return; }
        match path.symlink_metadata() {
            Ok(m) if m.is_file() && m.len() <= MAX as u64 => {
                use std::io::Read;
                let mut head = [0; MAGIC.len()];
                if std::fs::File::open(&path).and_then(|mut f| f.read_exact(&mut head)).is_err() || (head != MAGIC && &head != b"zust-body-1\n") {
                    return;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return,
        }
        // Keep the input length outside the compressed payload. Reject
        // replacements and deletions before reading the large tables.
        let encode = move || {
            let mut bytes = Vec::with_capacity(body.len() / 2);
            bytes.extend_from_slice(MAGIC);
            bytes.extend_from_slice(&key.to_le_bytes());
            bytes.extend_from_slice(&body[..prefix]);
            crate::cache_codec::pack_bodies(&mut bytes, &body[prefix..]);
            let sum = text_key(&bytes);
            bytes.extend_from_slice(&sum.to_le_bytes());
            bytes
        };
        // Overlap compression of a workspace program with the normal
        // cache and object writes. build_one joins these before returning.
        if let Some(s) = session {
            s.write_aside(path, encode);
        } else {
            let _ = crate::fsw::write(&path, encode());
        }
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

fn snapshot(src: &str, a: &Analysis, insts: &Insts, live: &[u32], blobs: &FxMap<u32, Blob>, roots: &[u32], ctx: &CrateCtx) -> Option<(Vec<u8>, usize)> {
    let workspace = !a.dep_ranges.is_empty();
    if a.archive || a.prog.opt || src.len() > 4 << 20
        || !workspace && (src.len() > 2 << 20 || !a.hoist_marks.is_empty())
    {
        return None;
    }
    let table = if workspace { entry_table(src, a, ctx)? } else { entry::record::<true>(src, a)? };
    let mut out = Vec::with_capacity(2 * src.len());
    out.extend_from_slice(&(src.len() as u32).to_le_bytes());
    // For workspaces keep the small site index outside the compressed
    // program. An unrelated edit can miss without decoding the program.
    let prefix = if workspace {
        out.extend_from_slice(&(table.len() as u32).to_le_bytes());
        out.extend_from_slice(&table);
        out.len()
    } else {
        put(&mut out, &table);
        4
    };
    if workspace {
        a.dep_ranges.penc(&mut out);
        a.ext_items.penc(&mut out);
        a.hoist_marks.penc(&mut out);
    }
    ctx.map.colfix.penc(&mut out);
    // For an unchanged prefix entry::insertion verifies the entire old
    // input before we decode any items. Keep only the appended prelude.
    // An empty source field is the compact form. A valid edit always
    // has a non-empty source with at least one function.
    if !workspace && let Some(extra) = crate::key::after_source(&a.src, src) {
        put(&mut out, b"");
        put(&mut out, extra.as_bytes());
    } else {
        put(&mut out, a.src.as_bytes());
    }
    a.prelude_line0.penc(&mut out);
    a.macro_spans.penc(&mut out);
    put_var(&mut out, a.items.len() as u64);
    let (mut previous, mut line) = (0, 0);
    for it in &a.items {
        it.kind.penc(&mut out);
        it.start.checked_sub(previous)?.penc(&mut out);
        it.end.checked_sub(it.start)?.penc(&mut out);
        it.line.checked_sub(line)?.penc(&mut out);
        (previous, line) = (it.start, it.line);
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
    Some((out, prefix))
}

struct Change<'a> {
    item: usize,
    text: &'a str,
    inline: bool,
}

fn analysis(r: &mut PRd<'_>, opts: &Options, edit: &Change<'_>, original: Option<&str>) -> Option<Analysis> {
    let saved = std::str::from_utf8(get(r)?).ok()?;
    let (text, extra) = if saved.is_empty() {
        (original?, std::str::from_utf8(get(r)?).ok()?)
    } else {
        (saved, "")
    };
    let mut prelude_line0 = usize::pdec(r)?;
    let mut macro_spans = Option::<crate::macro_spans::MacroSpans>::pdec(r)?;
    let n = r.len()?;
    let mut items = Vec::with_capacity(n);
    for _ in 0..n {
        let kind = ItemKind::pdec(r)?;
        let previous: Option<&SrcItem> = items.last();
        let start = previous.map_or(0, |it| it.start).checked_add(usize::pdec(r)?)?;
        let end = start.checked_add(usize::pdec(r)?)?;
        let line = previous.map_or(0, |it| it.line).checked_add(usize::pdec(r)?)?;
        if end > text.len() + extra.len() { return None; }
        items.push(SrcItem { kind, start, end, line, hash: 0, def_hash: 0, shape: None, idents: vec![], float_literal: false });
    }
    let item_cols = Vec::pdec(r)?;
    let prog = Program::pdec(r)?;
    let it = items.get_mut(edit.item)?;
    let (header, _) = text.get(it.start..it.end)?.split_once('\n')?;
    let at = it.start + header.len() + usize::from(!edit.inline);
    let mut src = String::with_capacity(text.len() + edit.text.len() + extra.len());
    src.push_str(&text[..at]);
    // Keep all original lines and scope coordinates. The new expression
    // is a single independent statement which cannot observe its location.
    // Compile it just after the opening brace and start a new source map
    // segment for the following line in the user's file.
    if edit.inline {
        if !header.ends_with("() {") { return None; }
        src.push(' ');
        src.push_str(edit.text.strip_suffix('\n')?);
    } else {
        src.push_str(edit.text);
    }
    src.push_str(&text[at..]);
    src.push_str(extra);
    let lines = if edit.inline { 0 } else { crate::newlines::count(edit.text.as_bytes()) };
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
        lowerings: Default::default(),
        doc_table: Default::default(), archive: false, late_err: None, item_region_errors: vec![], iface_fp: 0, src, hoist_marks: vec![],
        macro_spans, macro_spans_key: 0, items, item_cols, prog, trait_import_scope_key: None,
        trait_scope_item_base: None, blanket_scope_cache: None, trait_scope_names: Default::default(), fmt_by_position: Default::default(),
        cache_numeric_from_scopes: false, os_string_ext_scope_key: None, must_use_key: None,
        imported_variant_keys: Default::default(), refs: vec![], scoped_associated: Default::default(),
        group_keys: Default::default(), scoped_group_keys: Default::default(), nested_inline_keys: Default::default(), srefs: vec![], crefs: vec![],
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
    if s.prog_path.is_none() { return None; }
    object_at(s, src, &cache.path.with_extension("bodies"), cache.key, false).map(|v| v.bytes)
}

pub(super) struct Rebuilt {
    pub bytes: Vec<u8>,
    pub docs: Option<((usize, usize), (usize, u32))>,
    pub compiled: usize,
    pub hits: usize,
}

pub(super) fn object_at(s: &mut Session, src: &str, path: &Path, wanted: Key, workspace: bool) -> Option<Rebuilt> {
    use std::io::Read;
    if std::env::var_os("ZUSTC_NO_STAMP").is_some() { return None; }
    if !path.symlink_metadata().ok()?.is_file() { return None; }
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > MAX as u64 { return None; }
    let mut bytes = Vec::with_capacity(len as usize);
    bytes.resize(HEADER, 0);
    file.read_exact(&mut bytes).ok()?;
    let (key, old) = bytes.strip_prefix(MAGIC)?.split_at_checked(16)?;
    let old = u32::from_le_bytes(old.try_into().ok()?) as usize;
    let limit = if workspace { 513 } else { 2048 };
    if key != wanted.to_le_bytes() || !(1..=limit).contains(&src.len().checked_sub(old)?) { return None; }
    file.take((MAX - HEADER) as u64).read_to_end(&mut bytes).ok()?;
    let (data, sum) = bytes.split_at_checked(bytes.len().checked_sub(16)?)?;
    if sum != text_key(data).to_le_bytes() { return None; }
    let mut payload = data.get(HEADER..)?;
    let candidate = if workspace {
        let (len, rest) = payload.split_at_checked(4)?;
        let (sites, packed) = rest.split_at_checked(u32::from_le_bytes(len.try_into().ok()?) as usize)?;
        payload = packed;
        Some(workspace_edit(s, sites, src)?)
    } else { None };
    let body = crate::cache_codec::unpack(payload, MAX)?;
    let mut r = PRd::new(&body);
    let (item, text, original) = if let Some((item, text)) = candidate {
        (item, text, None)
    } else {
        let edit = entry::insertion::<true>(get(&mut r)?, src, |_| true)?;
        (edit.item, edit.text, Some(edit.original))
    };
    let edit = Change { item, text, inline: workspace };
    let extra = if workspace {
        let ranges = Vec::<(u32, u32, Vec<usize>, u32)>::pdec(&mut r)?;
        if ranges.len() != s.ctx.dep_ranges.len() || ranges.iter().zip(&s.ctx.dep_ranges)
            .any(|((a, b, deps, tag), (x, y, now, id))| a.checked_add(1) != Some(*x) || b.checked_add(1) != Some(*y) || deps != now || tag != id)
        {
            return None;
        }
        Some((ranges, Vec::pdec(&mut r)?, Vec::<(usize, usize)>::pdec(&mut r)?))
    } else { None };
    // A build will typecheck the full edited function for all its
    // instances below. There is no need for a synthetic check session.
    let mut ctx = s.ctx.clone();
    ctx.map.colfix = Vec::pdec(&mut r)?;
    let mut a = analysis(&mut r, &s.opts, &edit, original.as_deref())?;
    let mut shift = None;
    if let Some((ranges, ext, marks)) = extra {
        a.ext_items = ext;
        a.dep_ranges = ranges;
        let line = a.items[edit.item].line as u32 + 1;
        let next = ctx.map.segs.partition_point(|&(start, _, _)| start < line);
        let (start, file, first) = ctx.map.segs[next.checked_sub(1)?];
        for (row, _, _) in &mut ctx.map.segs[next..] {
            *row = row.checked_sub(1).filter(|&n| n > line)?;
        }
        ctx.map.segs.insert(next, (line, file, first + (line - start) + 1));
        shift = Some((next, line));
        a.hoist_marks = marks;
    }
    let lines = if workspace { 0 } else { crate::newlines::count(edit.text.as_bytes()) as u32 };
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
    let hits = blobs.len();
    let mut compiled = redo.len();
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
        compiled += missing.len();
        for id in missing {
            if insts.lock().unwrap().get(id).is_none() { return None; }
            blobs.insert(id, compile_id(&a, &insts, id).ok()?);
        }
    };
    if !workspace { check_unlinked(&a, &insts, &blobs).ok()?; }
    let insts = insts.into_inner().ok()?;
    let (bytes, funcs, data) = emit_object(&a, &ctx, &insts, &live, &mut blobs, graph, (None, &roots, layout)).ok()?;
    let docs = a.doc_table.get().copied().zip(shift);
    s.drop_done((insts, blobs, funcs, data));
    s.drop_done(a);
    Some(Rebuilt { bytes, docs, compiled, hits })
}

pub(super) fn update(s: &mut Session, src: &str, output: &Path, cache: &literals::Cache) -> Option<R<BuildReport>> {
    let obj = object(s, src, cache)?;
    Some(cache.link_object(&obj, &s.opts, output, "recompiled edited function"))
}

/// A key for the compiler options, dependency graph and paths. The
/// expanded source and the coordinates it came from are checked separately
/// when removing a candidate insertion.
pub(super) fn workspace_key(s: &Session, c: &CrateSpec) -> Key {
    let mut h = KeyHasher::new();
    h.add("workspace entries 1");
    h.add(&s.chk_file_key());
    h.add(&s.opts.target.id());
    h.add(&c.name);
    add_crate_cfg(&mut h, c, &s.opts, true);
    let ctx = &s.ctx;
    h.add(&ctx.deps);
    h.add(&ctx.externs);
    h.add(&ctx.env);
    h.add(&ctx.dep_editions);
    h.add(&ctx.test_harness);
    h.add(&ctx.map.files);
    h.add(&ctx.map.inputs);
    h.add(&ctx.map.externs);
    h.add(&ctx.map.crate_aliases);
    h.add(&ctx.map.cfg_err);
    h.finish()
}

// A candidate must reproduce the complete old source including selected
// dependency items. Undo the same line in the original input (used for
// lints), module segments and expansion contexts.
fn input_key(src: &str, ctx: &CrateCtx, edit: Option<(usize, &str, u32)>) -> Option<Key> {
    let map = &ctx.map;
    if map.volatile || !map.included.is_empty() || !map.included_code.is_empty() || !map.pending_includes.is_empty()
        || map.cfg_err.is_some() || map.segs.is_empty() || ctx.bodies_dropped > 0
    {
        return None;
    }
    let mut h = KeyHasher::new();
    let digest = |text: &str, at: usize, line: &str| {
        if text.get(at..at + line.len())? != line { return None; }
        let mut old = Vec::with_capacity(text.len() - line.len());
        old.extend_from_slice(&text.as_bytes()[..at]);
        old.extend_from_slice(&text.as_bytes()[at + line.len()..]);
        Some(text_key(&old))
    };
    if let Some((at, line, number)) = edit {
        h.add(&digest(src, at, line)?);
        let written = if let Some(raw) = ctx.written.as_deref() {
            let pos = crate::newlines::after_nth(raw.as_bytes(), number.checked_sub(1)? as usize)?;
            Some(digest(raw, pos, line)?)
        } else { None };
        h.add(&written);
        let next = map.segs.partition_point(|&(row, _, _)| row < number);
        if next == map.segs.len() {
            h.add(&map.segs);
        } else {
            h.add(&before_inserted_line(&map.segs, number)?);
        }
        h.add(&ctx.own_lines.checked_sub(1)?);
        let origin = if let Some(spans) = expansion_contexts(map) {
            if spans.from_template(at) || spans.token_origin(at).external { return None; }
            Some(spans.rewritten([(at, at + line.len(), 0)]).key())
        } else { None };
        h.add(&origin);
    } else {
        h.add(&text_key(src.as_bytes()));
        h.add(&ctx.written.as_deref().map(|t| text_key(t.as_bytes())));
        h.add(&map.segs);
        h.add(&ctx.own_lines);
        // Rewriting drops redundant context transitions. Normalize both
        // sides, including the snapshot that has no insertion to remove.
        h.add(&expansion_contexts(map).map(|s| s.rewritten([]).key()));
    }
    Some(h.finish())
}

fn entry_table(src: &str, a: &Analysis, ctx: &CrateCtx) -> Option<Vec<u8>> {
    let mut sites = Vec::new();
    let mut at = 0;
    let mut row = 1;
    for (i, it) in a.items.iter().enumerate().take(a.prog.prelude_from as usize) {
        if it.line >= ctx.own_lines as usize || it.line < row { continue; }
        let body = a.src.get(it.start..it.end)?;
        let Some((header, _)) = body.split_once('\n') else { continue };
        if !header.starts_with("fn ") || !header.ends_with("() {") { continue; }
        at += crate::newlines::after_nth(&src.as_bytes()[at..], it.line + 1 - row)?;
        row = it.line + 1;
        if src[..at - 1].ends_with(header) {
            sites.push((at, i, row as u32));
        }
    }
    if sites.is_empty() { return None; }
    let mut bytes = Vec::new();
    src.len().penc(&mut bytes);
    input_key(src, ctx, None)?.penc(&mut bytes);
    sites.penc(&mut bytes);
    Some(bytes)
}

fn workspace_edit<'a>(s: &Session, table: &[u8], src: &'a str) -> Option<(usize, &'a str)> {
    let mut r = PRd::new(table);
    let delta = src.len().checked_sub(usize::pdec(&mut r)?)?;
    if !(1..=513).contains(&delta) { return None; }
    let key = Key::pdec(&mut r)?;
    let sites = Vec::<(usize, usize, u32)>::pdec(&mut r)?;
    if !r.at_end() { return None; }
    let mut attempts = 0;
    for (at, item, number) in sites {
        let Some(text) = src.get(at..at + delta) else { continue };
        if !text.ends_with('\n') || !text.trim_start().starts_with("let _") || text.trim_end().contains('\n') {
            continue;
        }
        attempts += 1;
        if attempts > 8 { return None; }
        if independent(text) && input_key(src, &s.ctx, Some((at, text, number))) == Some(key) {
            crate::prep_spec::isolated_statement(src, at, at + delta, s.ctx.own_lines as usize, &s.ctx.deps)?;
            return Some((item, text));
        }
    }
    None
}

// No names introduced, control flow, destructors, user calls, panics
// or source-position effects. Use the same core identity functions that
// prelude selection keeps across edits. Reject overflowing literals here
// as integer overflow can be diagnosed before code generation.
fn independent(line: &str) -> bool {
    let Some((_, init)) = line.split_once('=') else { return false };
    let Some(expr) = init.trim().strip_suffix(';') else { return false };
    let expr = expr.trim();
    let number = if let Some((path, rest)) = expr.split_once('(') {
        let path = path.trim_end();
        if !matches!(path.strip_prefix("std::").or_else(|| path.strip_prefix("core::")),
            Some("convert::identity" | "hint::black_box")) { return false; }
        let Some(argument) = rest.strip_suffix(')') else { return false };
        argument.trim()
    } else { expr };
    let n = number.bytes().take_while(u8::is_ascii_digit).count();
    let Ok(value) = number[..n].parse::<u128>() else { return false };
    let bits = match &number[n..] {
        "i8" => 7, "u8" => 8, "i16" => 15, "u16" => 16, "" | "i32" => 31, "u32" => 32,
        "isize" | "i64" => 63, "usize" | "u64" => 64, "i128" => 127, "u128" => return true, _ => return false,
    };
    value < 1u128 << bits
}
