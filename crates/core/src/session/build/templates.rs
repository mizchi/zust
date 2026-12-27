//! Share machine code between instances of the same scalar source in
//! generated Rust. Only names of the item and one direct call can differ.
//! Each item still gets its own code, relocations, trap lines and edit slots.
use super::{
    Analysis, Blob, FxMap, Insts, ItemKind, Mutex, R, Session, SrcItem, Target, Ty, compile_id,
    shift_trap_lines,
};

type Abi<'a> = (&'a [Ty], Ty);

fn scalar(t: Ty) -> bool {
    t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Unit)
}

fn plain(a: &Analysis, id: u32) -> Option<(&SrcItem, Abi<'_>)> {
    let i = id as usize;
    let item = a.prog.item_of.get(i).copied().flatten()?;
    if item >= a.prog.prelude_from {
        return None;
    }
    let it = &a.items[item as usize];
    let sig = &a.prog.sigs[i];
    if it.kind != ItemKind::Normal
        || sig.is_main
        || sig.is_extern
        || sig.foreign_abi
        || sig.is_unsafe
        || sig.is_const
        || sig.export
        || a.prog.track_caller.contains(&id)
        || sig.target_features.is_some()
        || sig.variadic
        || !sig.has_body
        || !sig.generics.is_empty()
        || !scalar(sig.ret)
        || !sig.params.iter().copied().all(scalar)
        || !a.src[it.start..it.end].starts_with("fn ")
        || a.prog.names[i].starts_with("__")
    {
        return None;
    }
    let &[_, (lo, hi), ..] = it.idents.as_slice() else {
        return None;
    };
    let name = &a.src[lo as usize..hi as usize];
    if a.prog.names[i] != name || a.prog.index.get(name) != Some(&id) {
        return None;
    }
    Some((it, (&sig.params, sig.ret)))
}

#[derive(Hash, PartialEq, Eq)]
struct Shape<'a> {
    text: Vec<u8>,
    abi: Abi<'a>,
    call: Option<Abi<'a>>,
    first_col: u32,
}

#[derive(Clone, Copy)]
struct Instance {
    line: u32,
    call: Option<u32>,
}

fn shape(a: &Analysis, id: u32) -> Option<(Shape<'_>, Instance)> {
    let (it, abi) = plain(a, id)?;
    let first_col = a
        .item_cols
        .get(a.prog.item_of[id as usize]? as usize)
        .copied()
        .unwrap_or(0);
    let text = &a.src[it.start..it.end];
    if text.len() > 8192
        || !text.is_ascii()
        || text.contains([
            '\0', '\u{1}', '#', '"', '\'', '.', '!', '|', '&', '[', ']', '?', '@', '$',
        ])
        || text.contains("::")
        || text.contains("//")
        || text.contains("/*")
    {
        return None;
    }
    // Compare full bytes and the resolved primitive signatures. A
    // sentinel fills exactly the old name width, retaining columns,
    // token boundaries and literal offsets even on the first line.
    let mut key = Shape {
        text: text.as_bytes().to_vec(),
        abi,
        call: None,
        first_col,
    };
    let mut inst = Instance {
        line: u32::try_from(it.line).ok()?.checked_sub(1)?,
        call: None,
    };
    let (start, end) = it.idents[1];
    key.text[start as usize - it.start..end as usize - it.start].fill(0);
    // Only accept bare calls to a unique user function. Reject any
    // unknown free name, a binding shadowing a function, or a second
    // callee. Never abstract a function used as a value.
    let mut locals = vec![];
    let mut binding = false;
    let mut prev = end as usize;
    let mut header = true;
    for &(lo, hi) in &it.idents[2..] {
        let (lo, hi) = (lo as usize, hi as usize);
        let name = &a.src[lo..hi];
        if header && a.src[prev..lo].contains('{') {
            header = false;
        }
        prev = hi;
        let tail = a.src[hi..it.end].trim_start();
        match name {
            "let" => {
                binding = true;
                continue;
            }
            "mut" | "if" | "else" | "while" | "loop" | "break" | "continue" | "return" | "true"
            | "false" | "as" => continue,
            "fn" | "const" | "static" | "use" | "unsafe" => return None,
            _ => {}
        }
        if binding || header && tail.starts_with(':') {
            if a.prog.index.contains_key(name) {
                return None;
            }
            if locals.len() >= 32 {
                return None;
            }
            locals.push(name);
            binding = false;
        } else if tail.starts_with('(') {
            let &to = a.prog.index.get(name)?;
            if to == id || inst.call.is_some_and(|old| old != to) || locals.contains(&name) {
                return None;
            }
            let (_, call) = plain(a, to)?;
            inst.call = Some(to);
            key.call = Some(call);
            // Keep the exact callee name except for a numeric suffix.
            // This lets a generated family call different members while
            // retaining special names (e.g. intrinsics) verbatim.
            let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
            if Ty::prim(name).is_some() {
                return None;
            }
            key.text[lo + prefix.len() - it.start..hi - it.start].fill(1);
        } else if !locals.contains(&name) && Ty::prim(name).is_none() {
            return None;
        }
    }
    Some((key, inst))
}

fn rebind(a: &Analysis, b: &Blob, from: (u32, Instance), to: (u32, Instance)) -> Option<Blob> {
    let ((source, old), (id, new)) = (from, to);
    if b.line_base.is_some()
        || b.code_ref.is_some()
        || !b.datas.is_empty()
        || !b.data_relocs.is_empty()
        || !b.data_syms.is_empty()
        || !b.vtables.is_empty()
        || !b.clo_facts.is_empty()
    {
        return None;
    }
    let mut b = b.clone();
    let mut called = false;
    for r in &mut b.relocs {
        match &mut r.target {
            Target::Func(f) if Some(*f) == old.call => {
                *f = new.call?;
                called = true;
            }
            Target::Sym(_) => {}
            _ => return None,
        }
    }
    if called != old.call.is_some() {
        return None;
    }
    if (b.trap_base.is_some() || !b.traps.is_empty())
        && (b.trap_base != Some(old.line) || !shift_trap_lines(&mut b, old.line, new.line))
    {
        return None;
    }
    if let Some(sites) = a.inl.editable.get() {
        let mut slots = a.inl.emitted_literals.lock().unwrap();
        if let Some(old_slots) = slots.get(&source) {
            let mut moved = old_slots.clone();
            for (line, col, _) in &mut moved {
                let next = line.checked_sub(old.line)?.checked_add(new.line)?;
                if sites.get(&(*line, *col)) != sites.get(&(next, *col)) {
                    return None;
                }
                *line = next;
            }
            slots.insert(id, moved);
        }
    }
    Some(b)
}

impl Session {
    pub(super) fn compile_grouped(
        &self,
        a: &Analysis,
        insts: &Mutex<Insts>,
        ids: &[u32],
        src: &str,
    ) -> R<Vec<R<Blob>>> {
        if ids.len() < 16
            || !a.dep_ranges.is_empty()
            || a.archive
            || self.opts.opt
            || !a.inl.messages.is_empty()
            || a.inl.check_only
            || a.inl.record.is_some()
            || a.target != crate::target::Target::X86_64Linux
            || std::env::var_os("ZUSTC_NO_TEMPLATES").is_some()
        {
            return self.compile_many(a, insts, ids);
        }
        // Restrict sharing to flat, unexpanded modules with no imports,
        // user types, impls, macros, attributes, or scoped lints.
        let ok = crate::key::after_source(&a.src, src).is_some()
            && !self.opts.test
            && self.ctx.lib.is_none()
            && a.items[..a.prog.prelude_from as usize].iter().all(|it| {
                let text = &a.src[it.start..it.end];
                it.kind == ItemKind::Normal
                    && (text.starts_with("fn ")
                        || text.starts_with("pub fn ")
                        || text.starts_with("unsafe extern ")
                        || text.starts_with("extern "))
            });
        if !ok {
            return self.compile_many(a, insts, ids);
        }
        let mut groups = FxMap::default();
        let mut todo = vec![];
        let mut uses = vec![];
        for (i, &id) in ids.iter().enumerate() {
            if let Some((key, inst)) = shape(a, id) {
                let (j, first) = *groups.entry(key).or_insert((i, inst));
                if i != j {
                    uses.push(Some((j, first, inst)));
                    continue;
                }
            }
            todo.push(id);
            uses.push(None);
        }
        if ids.len() == todo.len() {
            return self.compile_many(a, insts, ids);
        }
        let mut compiled = self.compile_many(a, insts, &todo)?.into_iter();
        let mut out: Vec<R<Blob>> = Vec::with_capacity(ids.len());
        let mut reused = 0;
        let verify = std::env::var_os("ZUSTC_VERIFY_TEMPLATES").is_some();
        for (i, u) in uses.into_iter().enumerate() {
            if let Some((j, first, inst)) = u {
                if let Ok(b) = &out[j]
                    && let Some(b) = rebind(a, b, (ids[j], first), (ids[i], inst))
                {
                    if verify {
                        let slots = || a.inl.emitted_literals.lock().unwrap().get(&ids[i]).cloned();
                        let expected = slots();
                        let original = compile_id(a, insts, ids[i])?;
                        let mut v = Vec::new();
                        let mut w = Vec::new();
                        crate::build_cache::encode_local_blob(&b, &a.prog, &mut v);
                        crate::build_cache::encode_local_blob(&original, &a.prog, &mut w);
                        if v != w || expected != slots() {
                            return Err(format!(
                                "scalar template mismatch for {}",
                                a.prog.names[ids[i] as usize]
                            ));
                        }
                    }
                    reused += 1;
                    out.push(Ok(b));
                } else {
                    out.push(compile_id(a, insts, ids[i]));
                }
            } else if let Some(next) = compiled.next() {
                out.push(next);
            } else {
                break;
            }
        }
        if verify {
            eprintln!("{} of {} reused", reused, ids.len());
        }
        Ok(out)
    }
}
