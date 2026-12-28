//! The build part of session (feature `build`): turning fns into machine code (lower), fork parallelism, objects, linking, workspaces.
//! Analysis and check (LSP) live in the parent session and do not depend on the backend

mod templates;
mod discarded;
mod docs;
mod expansion;
mod image;
mod failed_literal;
pub(super) mod recordings;

use super::*;
use crate::acg::{DataSym, Target};
use crate::minclif::{DataDef, Reloc};
// (Fx hashing: deterministic and cheaper than the std map's random-seeded SipHash)
type HashMap<K, V> = crate::fxhash::FxMap<K, V>;

/// The fns (and instances) a Blob refers to: its calls and address-takings, its vtables' slots, and the fn pointers
/// in its data
pub(super) fn blob_fns(b: &Blob) -> impl Iterator<Item = u32> + '_ {
    b.relocs.iter().filter_map(|r| match r.target { Target::Func(i) => Some(i), _ => None })
        .chain(b.vtables.iter().flatten().copied())
        .chain(b.data_fns())
}

// Enter a variadic definition with its last internal parameter pointing
// to the SysV va_list. Save the entire register area before either backend
// can reuse an argument register. The wrapped body uses the ordinary ABI.
fn sysv_va_entry(params: &[crate::ir::Type], aggregate: u8, sret: bool) -> R<Vec<u8>> {
    use crate::ir::Type;
    let Some((&Type::I64, named)) = params.split_last() else { return Err("invalid VaList parameter".into()) };
    let mut gp = 0usize;
    let mut fp = 0usize;
    for p in named {
        match p {
            Type::F32 | Type::F64 => fp += 1,
            Type::I8 | Type::I16 | Type::I32 | Type::I64 => gp += 1,
            _ => return Err("unsupported named variadic parameter".into()),
        }
    }
    let regs = [7u8, 6, 2, 1, 8, 9]; // rdi, rsi, rdx, rcx, r8, r9
    if gp >= regs.len() || fp > 8 {
        return Err("stack-passed named variadic parameters are not supported".into());
    }
    // 24 bytes of va_list, 8 bytes of padding, 176 register bytes,
    // and 8 more to align rsp before the call.
    let mut code = vec![0x48, 0x81, 0xec, 216, 0, 0, 0];
    for (i, &reg) in regs.iter().enumerate() {
        code.extend_from_slice(&[0x48 | ((reg >> 3) << 2), 0x89, 0x44 | ((reg & 7) << 3), 0x24, (32 + 8 * i) as u8]);
    }
    for (i, &reg) in regs.iter().enumerate().take(gp) {
        if aggregate & (1 << i) != 0 {
            // lea reg, [rsp + saved argument offset]
            code.extend_from_slice(&[0x48 | ((reg >> 3) << 2), 0x8d, 0x44 | ((reg & 7) << 3), 0x24, (32 + 8 * i) as u8]);
        }
    }
    for i in fp..8 {
        // movaps [rsp + 32 + 48 + 16*i], xmm_i
        code.extend_from_slice(&[0x0f, 0x29, 0x84 | ((i as u8) << 3), 0x24]);
        code.extend_from_slice(&(80u32 + 16 * i as u32).to_le_bytes());
    }
    code.extend_from_slice(&[0xc7, 0x04, 0x24, (gp * 8) as u8, 0, 0, 0]);
    code.extend_from_slice(&[0xc7, 0x44, 0x24, 4, (48 + fp * 16) as u8, 0, 0, 0]);
    code.extend_from_slice(&[0x48, 0x8d, 0x84, 0x24, 224, 0, 0, 0, 0x48, 0x89, 0x44, 0x24, 8]);
    code.extend_from_slice(&[0x48, 0x8d, 0x44, 0x24, 32, 0x48, 0x89, 0x44, 0x24, 16]);
    let reg = regs[gp];
    code.extend_from_slice(&[0x48 | (reg >> 3), 0x89, 0xe0 | (reg & 7)]); // mov arg, rsp
    let epilogue = if sret { 13 } else { 8 };
    while (code.len() + 5 + epilogue) % 16 != 0 { code.push(0x90); }
    code.extend_from_slice(&[0xe8, epilogue as u8, 0, 0, 0]);
    if sret { code.extend_from_slice(&[0x48, 0x8b, 0x44, 0x24, 32]); } // return saved rdi
    code.extend_from_slice(&[0x48, 0x81, 0xc4, 216, 0, 0, 0, 0xc3]);
    Ok(code)
}

/// Turns the record into machine code and makes a Blob
pub(super) fn lower_blob(a: &Analysis, id: u32, mut c: acg::Compiled, req: Vec<u32>) -> R<(Blob, Vec<u32>)> {
    if let Some(body) = &c.naked {
        let (code, relocs) = assemble_naked(&body.text, &body.symbols)?;
        return Ok((c.into_blob(code, relocs, vec![])?, req));
    }
    let mut literals = Vec::new();
    let (code, relocs, traps) = recordings::lower(a, &mut c, &mut literals)?;
    if !c.rec.literals.is_empty() {
        if literals.is_empty() || c.va_start.is_some() {
            // One instance can use a different backend or a variadic shim.
            // Its source locations must not be used by other instances.
            literals = c.rec.literals.iter().map(|&(_, l, c)| (l, c, usize::MAX)).collect();
        }
        if !c.relative_lines() {
            literals.retain(|&(line, _, _)| line != 0);
        }
        a.inl.emitted_literals.lock().unwrap().insert(id, literals);
    }
    let mut code = code;
    let mut relocs = relocs;
    let mut traps = traps;
    for r in &mut relocs {
        if let Some(name) = r.name.strip_prefix("\x03win64") {
            if !matches!(r.kind, 2 | 4) || r.addend != -4 { return Err("unsupported win64 call relocation".into()); }
            // Adapt the caller, keeping the callee's entry point naked.
            // 32 bytes of home space, two stack slots and call alignment.
            let at = r.offset as usize;
            let delta = i32::try_from(code.len() as i64 - at as i64 - 4).map_err(|_| "win64 thunk out of range")?;
            code[at..at + 4].copy_from_slice(&delta.to_le_bytes());
            code.extend_from_slice(&[
                0x48, 0x83, 0xec, 56,                         // sub rsp, 56
                0x4c, 0x89, 0x44, 0x24, 32,                   // mov [rsp + 32], r8
                0x4c, 0x89, 0x4c, 0x24, 40,                   // mov [rsp + 40], r9
                0x49, 0x89, 0xc9, 0x49, 0x89, 0xd0,           // mov r9, rcx / mov r8, rdx
                0x48, 0x89, 0xf9, 0x48, 0x89, 0xf2, 0xe8,     // mov rcx, rdi / mov rdx, rsi / call
            ]);
            r.name = name.to_owned();
            r.offset = code.len() as u32;
            code.extend_from_slice(&[0, 0, 0, 0, 0x48, 0x83, 0xc4, 56, 0xc3]); // add rsp, 56 / ret
        }
    }
    if let Some((aggregate, sret)) = c.va_start {
        if a.target != crate::target::Target::X86_64Linux { return Err("variadic definitions need x86-64 System V".into()); }
        let mut entry = sysv_va_entry(&c.rec.params, aggregate, sret)?;
        let prefix = entry.len() as u32;
        for r in &mut relocs { r.offset += prefix; }
        for (offset, _) in &mut traps { *offset += prefix; }
        entry.append(&mut code);
        code = entry;
    }
    Ok((c.into_blob(code, relocs, traps)?, req))
}

/// Makes an ELF .o from source (no cache and no parallelism)
pub fn build_object(src0: &str, opt: bool) -> R<Vec<u8>> {
    let mut s = Session::new(Options { opt, no_cache: true, jobs: 1, ..Default::default() });
    let a = s.analyze(src0)?;
    s.compile_object(&a, src0, &mut BuildReport::default(), None, None).map_err(|e| build_const_err(e, src0, &a))
}

/// The build path also places evaluation failures diagnosed while lowering a use.
fn build_const_err(e: String, src: &str, a: &Analysis) -> String {
    if !e.ends_with("(E0080)") { return e; }
    let from_use = e.starts_with("0:1: in constant `");
    let placed = const_err_line(e, src, a);
    if from_use {
        // Codegen can reach a bad constant before the final initializer pass.
        let mut errors = vec![placed];
        collect_const_errors(a, src, &mut errors, false);
        errors.join("\n")
    } else {
        placed
    }
}

/// Makes an executable from source (no cache and no parallelism)
pub fn build(src: &str, output: &std::path::Path, opt: bool, linker: Option<&str>) -> R<()> {
    let mut s = Session::new(Options { opt, no_cache: true, jobs: 1, linker: linker.map(|l| l.to_string()), ..Default::default() });
    s.build(src, output).map(|_| ())
}


impl Session {
    /// How many jobs compile_many splits n fns across (at least 16 per child; ZUSTC_BUILD_PAR_MIN for tests: 1 splits
    /// nearly every wave)
    fn compile_jobs(&self, n: usize) -> usize {
        let per_job = std::env::var("ZUSTC_BUILD_PAR_MIN").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(16).max(1);
        self.opts.jobs.min(n / per_job).max(1)
    }

    /// Compiles ids (split across forked child processes when jobs > 1 and there are many). The results are in the same
    /// order as ids, each fn's: the first error is the build's, and the fns compiled are kept all the same (here, up to
    /// the first error)
    fn compile_many(&self, a: &Analysis, insts: &Mutex<Insts>, ids: &[u32]) -> R<Vec<R<Blob>>> {
        let jobs = self.compile_jobs(ids.len());
        // (forked only from a process of one thread (single_threaded))
        if cfg!(target_arch = "wasm32") || jobs <= 1 || !single_threaded() {
            let mut out = vec![];
            for &id in ids {
                let r = compile_id(a, insts, id);
                let failed = r.is_err();
                out.push(r);
                if failed {
                    break;
                }
            }
            return Ok(out);
        }
        // A worker sends one record per compiled function. Tag 0 carries a
        // blob, 1 an error, 2 a blob with the editable message slots
        // recorded during lowering, 3 a blob with literal positions.
        // The two uses are disjoint (workspace and standalone).
        // Child writes to the mutex are private.
        let track_literals = a.inl.editable.get().is_some();
        let track_messages = !a.inl.messages.is_empty();
        let mut kids = vec![];
        for k in 0..jobs {
            let mut fds = [0i32; 2];
            // SAFETY: fds is 2 ints
            if unsafe { c_pipe(fds.as_mut_ptr()) } != 0 {
                return Err("pipe failed".into());
            }
            // SAFETY: the child only compiles and writes, then calls _exit
            let pid = fork_counted();
            if pid < 0 {
                return Err("fork failed".into());
            }
            if pid == 0 {
                unsafe { c_close(fds[0]) };
                let mut buf = vec![];
                let mut i = k;
                while i < ids.len() {
                    let at = buf.len();
                    crate::build_cache::put_uv(&mut buf, i as u64);
                    if track_messages {
                        a.inl.emitted_messages.lock().unwrap().clear();
                    }
                    match compile_id(a, insts, ids[i]) {
                        Ok(b) => {
                            let mut e = vec![];
                            {
                                let g = insts.lock().unwrap();
                                // (a Blob that names an instance the encoding cannot write is not sent: the parent
                                // compiles that fn again. A closure's fn-pointer instance (request_fnptr) is written as
                                // the closure's own, so the parent's code called the closure through a fn pointer
                                // with its environment's parameter, and got the arguments wrong (#192))
                                if !sendable(a, &*g, blob_fns(&b)) {
                                    buf.truncate(at);
                                    i += jobs;
                                    continue;
                                }
                                crate::build_cache::encode_blob(&b, &a.prog, &*g, &mut e);
                            }
                            let slots = track_messages.then(|| a.inl.emitted_messages.lock().unwrap());
                            let emitted = track_literals.then(|| a.inl.emitted_literals.lock().unwrap().remove(&ids[i])).flatten();
                            let slots = emitted.as_ref().or_else(|| slots.as_deref().filter(|v| !v.is_empty()));
                            buf.push(if emitted.is_some() { 3 } else if slots.is_some() { 2 } else { 0 });
                            crate::build_cache::put_uv(&mut buf, e.len() as u64);
                            if let Some(slots) = slots {
                                crate::build_cache::put_uv(&mut buf, slots.len() as u64);
                                for &(line, root, index) in slots {
                                    crate::build_cache::put_uv(&mut buf, line as u64);
                                    crate::build_cache::put_uv(&mut buf, root as u64);
                                    crate::build_cache::put_uv(&mut buf, index as u64);
                                }
                            }
                            buf.extend_from_slice(&e);
                        }
                        Err(m) => {
                            buf.push(1);
                            crate::build_cache::put_uv(&mut buf, m.len() as u64);
                            buf.extend_from_slice(m.as_bytes());
                        }
                    }
                    i += jobs;
                }
                write_all(fds[1], &buf);
                unsafe { c_close(fds[1]) };
                unsafe { c_exit(0) };
            }
            unsafe { c_close(fds[1]) };
            kids.push((pid, fds[0]));
        }
        let mut res: Vec<Option<Result<Vec<u8>, String>>> = (0..ids.len()).map(|_| None).collect();
        for &(pid, fd) in &kids {
            let d = read_all(fd);
            unsafe { c_close(fd) };
            let mut st = 0i32;
            unsafe { c_waitpid(pid, &mut st, 0) };
            let mut r = crate::build_cache::Rd { d: &d, pos: 0 };
            'records: while r.pos < d.len() {
                let (Some(i), Some(tag), Some(n)) = (r.uv(), r.u8(), r.uv()) else { break };
                let mut slots = Vec::new();
                if matches!(tag, 2 | 3) {
                    let Some(count) = r.uv() else { break };
                    for _ in 0..count {
                        let (Some(line), Some(root), Some(index)) = (r.uv(), r.uv(), r.uv()) else { break 'records };
                        slots.push((line as u32, root as u32, index as usize));
                    }
                }
                let Some(body) = r.take(n as usize) else { break };
                if tag == 3 {
                    let Some(&id) = ids.get(i as usize) else { break };
                    a.inl.emitted_literals.lock().unwrap().insert(id, slots);
                } else if !slots.is_empty() {
                    a.inl.emitted_messages.lock().unwrap().extend(slots);
                }
                let v = if tag == 1 { Err(String::from_utf8_lossy(body).into_owned()) } else { Ok(body.to_vec()) };
                if let Some(slot) = res.get_mut(i as usize) {
                    *slot = Some(v);
                }
            }
        }
        // (read back in order: instances the children requested are requested again here; the failure is the first one in ids order)
        let mut out = vec![];
        for (i, r) in res.into_iter().enumerate() {
            match r {
                Some(Ok(d)) => out.push(crate::build_cache::decode_blob(&d, &a.prog, insts).ok_or_else(|| "internal: cannot decode a compiled function".to_string())),
                Some(Err(m)) => out.push(Err(m)),
                None => {
                    // (the child crashed: compile that fn here (if it gives an error, that error comes out))
                    out.push(compile_id(a, insts, ids[i]));
                }
            }
        }
        Ok(out)
    }

    /// Makes the .o of an analyzed program (looks up the cache; if missing, compiles and puts it in the cache)
    fn compile_object(&mut self, a: &Analysis, src: &str, rep: &mut BuildReport, tm: Option<&mut Timer>, mut image: Option<&mut image::Pending>) -> R<Vec<u8>> {
        let mut editable = image.is_some() && a.dep_ranges.is_empty();
        // (minclif's code is x86-64's: another architecture's comes from a backend, Cranelift's (Options::backend))
        if a.target.is_aarch64() && a.cl.is_none() {
            return Err(format!("the minclif backend writes x86-64 only (use the Cranelift backend for {})", a.target.triple()));
        }
        // The prelude contains many unrelated methods with the same
        // name. Follow actual calls, vtables and data references to them
        // below. Keep the source-level reach for diagnostics on user code.
        let prelude = |i: usize| a.prog.item_of[i].is_some_and(|ii| ii >= a.prog.prelude_from);
        let mut live = a.prog.reachable(&a.refs);
        for (i, seen) in live.iter_mut().enumerate() {
            if *seen && prelude(i) {
                *seen = false;
            }
        }
        if a.archive {
            for (id, seen) in live.iter_mut().enumerate() {
                *seen |= a.archive_fn(id);
            }
        }
        let mut user_live: Vec<u32> = (0..a.prog.names.len()).filter(|&i| live[i] && concrete(&a.prog, i) && !a.is_ext(i as u32)).map(|i| i as u32).collect();
        let insts = Mutex::new(Insts::new(&a.prog));
        let mut blobs: FxMap<u32, Blob> = FxMap::default();
        let log_compiled = std::env::var_os("ZUSTC_LOG_COMPILED").is_some();
        let mut graph = ObjectGraph::default();
        let mut roots: Vec<u32> = user_live.iter().copied().filter(|&id| {
            let s = &a.prog.sigs[id as usize];
            s.is_main || s.export || a.archive_fn(id as usize)
        }).collect();
        let used_statics = used_static_roots(a);
        let mut static_roots = if a.archive {
            a.prog.consts.iter().enumerate().filter_map(|(id, c)| {
                (c.stat.is_some() && a.archive_export(c.item)).then_some(id as u32)
            }).collect()
        } else if self.ctx.lib.is_some() {
            // (a library's statics are its object's, whether or not its own code names one: a dependent's code does,
            // `pub static`, and so does the instance a dependent makes of this crate's generic fn)
            a.prog.consts.iter().enumerate().filter_map(|(id, c)| {
                (c.stat.is_some() && c.item < a.prog.prelude_from && !a.ext_items[c.item as usize]).then_some(id as u32)
            }).collect()
        } else {
            used_statics.clone()
        };
        if self.ctx.lib.is_some() {
            graph.unnamed_roots = static_roots.iter().copied().collect();
        }
        let mut wave = user_live.clone();
        let mut body_keys = FxMap::default();
        // (the groups of fns referred to whose fns are all live: a body that refers to one again adds none of them. The
        // traits bench's waves of instances of a few generic bodies collected each group's fns once per instance, and
        // took them off the stack as live. Which fns are added, and in which order, is as before: a fn that is live is
        // passed over where it is taken off)
        let mut gdone = vec![false; a.prog.ref_groups.len()];
        let mut gpushed: Vec<u32> = vec![];
        let refs_of = |id: usize, live: &[bool], gdone: &mut [bool], gpushed: &mut Vec<u32>| -> Vec<u32> {
            let mut v: Vec<u32> = vec![];
            for &g in &a.refs[id] {
                if gdone[g as usize] {
                    continue;
                }
                let n = v.len();
                v.extend(a.prog.ref_groups[g as usize].iter().copied().filter(|&f| !live[f as usize]));
                if v.len() == n {
                    gdone[g as usize] = true;
                } else {
                    gpushed.push(g);
                }
            }
            v.sort_unstable();
            v.dedup();
            v
        };
        while !wave.is_empty() || !static_roots.is_empty() {
            let cur = wave.clone();
            let mut misses = vec![];
            let mut keys: FxMap<u32, Key> = FxMap::default();
            for &id in &wave {
                if blobs.contains_key(&id) || keys.contains_key(&id) {
                    continue;
                }
                let k = self.key_of_for(a, &insts, id, false, &mut body_keys).0;
                keys.insert(id, k);
                // (a fn with locations written into it is not used if its item's start line has changed)
                let lb = {
                    let g = insts.lock().unwrap();
                    a.line_base_for(&*g, id)
                };
                let raw = self.get_bytes(k);
                if log_compiled && raw.is_some() {
                    let d = crate::build_cache::decode_blob(raw.unwrap(), &a.prog, &insts);
                    match &d {
                        None => eprintln!("decode-fail {}", a.prog.names[insts.lock().unwrap().body_of(id) as usize]),
                        Some(b) if !(b.line_base.is_none() || b.line_base == lb) => eprintln!("line-mismatch {} {:?} -> {:?} (prelude_line0 {})", a.prog.names[insts.lock().unwrap().body_of(id) as usize], b.line_base, lb, a.prelude_line0),
                        _ => {}
                    }
                }
                // (one whose places are only its trap table's is used where its item has moved, the table's lines
                // moved with it)
                let hit = raw.and_then(|d| crate::build_cache::decode_blob(d, &a.prog, &insts)).filter(|b| b.line_base.is_none() || b.line_base == lb)
                    .and_then(|mut b| match (b.trap_base, lb) {
                        (Some(from), Some(to)) if from != to => shift_trap_lines(&mut b, from, to).then_some(b),
                        (Some(_), None) => None,
                        _ => Some(b),
                    });
                match hit {
                    Some(b) => {
                        rep.fns_hit += 1;
                        blobs.insert(id, b);
                    }
                    None => misses.push(id),
                }
            }
            if log_compiled {
                let g = insts.lock().unwrap();
                for &id in &misses {
                    let b = g.body_of(id);
                    let args = g.get(id).map(|i| i.args.iter().map(|&t| a.prog.tn(t)).collect::<Vec<_>>().join(",")).unwrap_or_default();
                    eprintln!("compiled {}<{args}>", a.prog.names[b as usize]);
                }
            }
            // (fns split across forked jobs: the preparation that verifies a predicted one, beside which this may run
            // (analyze_then), is waited for first, as a fork needs a process of one thread; and a prediction that
            // missed stops this here, to be done again of the analysis done again)
            if self.compile_jobs(misses.len()) > 1 && !self.settle_speculation() {
                return Err(SPEC_MISSED.into());
            }
            // Literal offsets come from the emitter. Even one cached function
            // means this object cannot seed a complete literal cache. Wait
            // for the first wave's lookups before scanning the source, but
            // set the table before any worker starts emitting code.
            if editable {
                editable = false;
                if rep.fns_hit == 0 && !a.archive && native_libs(&a.src, &a.items, &self.opts.lib_dirs).is_empty() {
                    let sites = literals::candidates(src, &a.src);
                    if !sites.is_empty() {
                        let _ = a.inl.editable.set(sites);
                    }
                }
            }
            let compiled = self.compile_grouped(a, &insts, &misses, src)?;
            rep.fns_compiled += misses.len();
            // (the first error in the wave's order is the build's; the fns compiled before and beside it are kept in the
            // cache, which a build that fails saves too (build_one): the next build of the same text compiles none of
            // them again)
            let mut failed = None;
            for (&id, b) in misses.iter().zip(compiled) {
                let b = match b {
                    Ok(b) => b,
                    Err(e) => {
                        failed.get_or_insert(e);
                        continue;
                    }
                };
                if !self.opts.no_cache {
                    // A function recompiled in the parent can still refer to
                    // unresolved type arguments. Keep its code for this link
                    // without persisting a record the reader cannot resolve.
                    let g = insts.lock().unwrap();
                    if nameable(a, &g, blob_fns(&b)) {
                        let mut e = vec![];
                        crate::build_cache::encode_blob(&b, &a.prog, &g, &mut e);
                        drop(g);
                        self.put(keys[&id], e);
                    }
                }
                blobs.insert(id, b);
            }
            if let Some(e) = failed {
                return Err(e);
            }
            wave = std::mem::take(&mut insts.lock().unwrap().pending);
            // (the fns that an expanded body calls are not reachable from the caller's names: also compile the non-generic fns that relocations point to)
            // (vtable slots too: the methods of one's own type made into `Box<dyn Shape>` are not necessarily reachable by name
            //  (the call is inside a fn of a dependency crate, whose body has been removed in the interface))
            for &id in &cur {
                if let Some(b) = blobs.get(&id) {
                    let fs = b.relocs.iter().filter_map(|r| if let Target::Func(f) = r.target { Some(f) } else { None });
                    let vs = b.vtables.iter().flat_map(|v| v.iter().copied());
                    for f in fs.chain(vs).chain(b.data_fns()) {
                        if f != u32::MAX && acg::vt_lit(f).is_none() && (f as usize) < a.prog.names.len() && concrete(&a.prog, f as usize) && !a.is_ext(f) && !blobs.contains_key(&f) && !live[f as usize] {
                            live[f as usize] = true;
                            user_live.push(f);
                            wave.push(f);
                        }
                    }
                }
            }
            wave.retain(|id| !blobs.contains_key(id));
            let starts: Vec<u32> = {
                let g = insts.lock().unwrap();
                wave.iter().map(|&id| g.body_of(id)).collect()
            };
            // (the fns referred to, in the order of their ids, as before the groups (#188): the order they are pushed in is
            // the order of the functions in the object)
            // (a body more instances of the wave have is expanded once, where it is last: its fns are taken off the
            // stack there first)
            let mut stack: Vec<u32> = {
                let mut seen: FxSet<u32> = FxSet::default();
                let mut lists: Vec<Vec<u32>> = vec![];
                for &b in starts.iter().rev() {
                    if seen.insert(b) {
                        lists.push(refs_of(b as usize, &live, &mut gdone, &mut gpushed));
                    }
                }
                lists.into_iter().rev().flatten().collect()
            };
            if starts.iter().any(|&b| matches!(a.prog.names[b as usize].as_str(), "__exr_display" | "__exr_debug")) {
                stack.extend((0..a.prog.names.len() as u32).filter(|&i| matches!(a.prog.sigs[i as usize].impl_trait.as_deref(), Some("Display" | "Debug"))));
            }
            while let Some(i) = stack.pop() {
                if prelude(i as usize) || std::mem::replace(&mut live[i as usize], true) {
                    continue;
                }
                if a.is_ext(i) {
                    continue;
                }
                stack.extend(refs_of(i as usize, &live, &mut gdone, &mut gpushed));
                if concrete(&a.prog, i as usize) && !blobs.contains_key(&i) {
                    user_live.push(i);
                    wave.push(i);
                }
            }
            // (the stack taken off: the fns of the groups pushed are live)
            for g in gpushed.drain(..) {
                gdone[g as usize] = true;
            }
            if wave.is_empty() {
                roots = graph.follow(a, &self.ctx, &insts, &blobs, roots, std::mem::take(&mut static_roots))?;
                for &f in &roots {
                    if (f as usize) < live.len() && !live[f as usize] {
                        live[f as usize] = true;
                        user_live.push(f);
                    }
                }
                wave.extend_from_slice(&roots);
            }
        }
        let mut errors = Vec::new();
        // (a name a constant's value writes that resolves to nothing: build_output looked before the code)
        collect_const_errors(a, src, &mut errors, false);
        if !errors.is_empty() { return Err(errors.join("\n")); }
        let insts = insts.into_inner().unwrap();
        self.record_bodies(a, &insts, &blobs);
        if let Some(pending) = image.as_deref_mut() && self.prog_path.is_some()
            && (rep.fns_hit == 0 || !a.dep_ranges.is_empty() && rep.fns_compiled > rep.fns_hit)
            && !a.archive && native_libs(&a.src, &a.items, &self.opts.lib_dirs).is_empty()
        {
            pending.capture(src, a, &insts, &user_live, &blobs, &used_statics, &self.ctx);
        }
        if let Some(tm) = tm {
            tm.lap("codegen", format!("{} hit / {} compiled ({} generic instances, {} jobs)", rep.fns_hit, rep.fns_compiled, insts.instance_count(), self.opts.jobs));
        }
        let (object, funcs, data) = emit_object(a, &self.ctx, &insts, &user_live, &mut blobs, graph, (self.opts.module_writer, &used_statics, image::Layout::Capture(image)))?;
        let insts = Mutex::new(insts);
        if self.ctx.deps.is_empty() && self.ctx.lib.is_none() {
            check_unlinked(a, &insts, &blobs)?;
        }
        self.drop_done((insts, blobs, funcs, data));
        Ok(object)
    }

    fn build_output(&mut self, src: &str, tm: &mut Timer, editable: Option<&mut image::Pending>) -> R<(Analysis, Vec<u8>, BuildReport)> {
        let mut rep = BuildReport::default();
        let a = self.analyze(src).map_err(|e| self.analysis_error_location(src, e))?;
        rep.items_parsed = a.n_parsed;
        tm.lap("front", format!("{} items, {} parsed", a.items.len(), a.n_parsed));
        // (a name a constant's or a static's value writes that resolves to nothing, E0425 / E0433, before the code that
        // would read it reports it without its place: in a file of its own, of no other crate)
        if self.ctx.map.inputs.len() <= 1 && self.ctx.deps.is_empty()
            && let Some(error) = a.prog.consts.iter().take_while(|c| c.item < a.prog.prelude_from)
                .filter(|c| a.ext_items.get(c.item as usize) != Some(&true))
                .find_map(|c| super::unresolved_const_error(&a, src, c))
        {
            return Err(error);
        }
        let mut mismatches = Vec::new();
        super::const_literal_errors(&a, src, &mut mismatches);
        if !mismatches.is_empty() { return Err(mismatches.join("\n")); }
        let obj = self.compile_object(&a, src, &mut rep, Some(tm), editable)
            .map_err(|e| build_const_err(super::unhoist_err(&a, self.written_err(src, &a.src, e)), src, &a))?;
        if let Some(e) = &a.late_err {
            return Err(super::unhoist_err(&a, self.written_err(src, &a.src, e.clone())));
        }
        tm.lap("object", format!("{} bytes", obj.len()));
        rep.object_bytes = obj.len();
        Ok((a, obj, rep))
    }

    /// Emits a WebAssembly module directly to memory with the configured backend.
    pub fn build_module(&mut self, src: &str) -> R<Vec<u8>> {
        if self.opts.module_writer.is_none() {
            return Err("no module writer configured".into());
        }
        let t0 = now_ns();
        let mut tm = Timer { on: self.opts.time, last: t0, start: t0 };
        let (_, bytes, _) = self.build_output(src, &mut tm, None)?;
        Ok(bytes)
    }

    /// Builds the crate's native or WebAssembly output from source.
    pub fn build(&mut self, src: &str, output: &std::path::Path) -> R<BuildReport> {
        let t0 = now_ns();
        let mut tm = Timer { on: self.opts.time, last: t0, start: t0 };
        self.build_with_edits(src, output, None, &mut tm)
    }

    fn build_with_edits(&mut self, src: &str, output: &std::path::Path, edits: Option<&literals::Cache>, tm: &mut Timer) -> R<BuildReport> {
        let mut pending = image::Pending::default();
        let (a, obj, mut rep) = self.build_output(src, tm, edits.map(|_| &mut pending))?;
        // (wasm32: the module is the output, nothing to link)
        if self.opts.module_writer.is_some() {
            if !std::fs::read(output).is_ok_and(|old| old == obj) {
                crate::fsw::write(output, &obj).map_err(|e| format!("{}: {e}", output.display()))?;
                rep.linked = true;
            }
            if self.opts.time {
                eprintln!("  {:<10} {:>8.2} ms", "total", (now_ns() - tm.start) as f64 / 1e6);
            }
            self.drop_done(a);
            return Ok(rep);
        }
        // (`x` -> `x.o`, `x.cold` -> `x.cold.o`: not `x.o`, which another output `x` would share, and whose object
        // equal to its own would skip relinking `x`)
        let obj_path = match output.extension() {
            Some(_) => {
                let mut o = output.as_os_str().to_owned();
                o.push(".o");
                std::path::PathBuf::from(o)
            }
            None => output.with_extension("o"),
        };
        // The link is skipped when the object is the one the output was last linked from. The cache keeps that
        // object's hash and the output's stat stamp right after the link (forge leaves a hash next to each output
        // in the same way), so the object itself need not stay on disk: it is written for the linker and removed
        // after it, unless `--keep-obj`. (A stamp that moved means the output was changed or replaced since: a
        // directory, a FIFO or another kind of output at the path never matches a regular file's stamp.)
        let link_key = {
            let mut h = crate::key::KeyHasher::new();
            h.add("zustc-linked-object");
            h.add(&a.archive);
            h.finish()
        };
        let obj_hash = object_hash(&obj);
        // (portable fields only: zust-core is also built for wasm32, where `std::os::unix` does not exist)
        let linked = |obj_hash: crate::key::Key| -> Option<Vec<u8>> {
            let m = std::fs::metadata(output).ok().filter(|m| m.is_file())?;
            let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
            let mut v = Vec::with_capacity(40);
            v.extend_from_slice(&obj_hash.to_le_bytes());
            for x in [m.len(), t.as_secs(), t.subsec_nanos() as u64] {
                v.extend_from_slice(&x.to_le_bytes());
            }
            Some(v)
        };
        let same = self.get(link_key).is_some_and(|old| linked(obj_hash).is_some_and(|now| now == old));
        if same {
            tm.lap("link", "skipped (object unchanged)".to_string());
        } else {
            crate::fsw::write(&obj_path, &obj).map_err(|e| e.to_string())?;
            let res = if a.archive {
                write_archive(&obj_path, output).map(|()| "ar".to_string())
            } else {
                let libs = native_libs(&a.src, &a.items, &self.opts.lib_dirs);
                let mut objs: Vec<&std::path::Path> = vec![obj_path.as_path()];
                objs.extend(libs.iter().map(|l| l.as_path()));
                self.opts.link(&objs, output)
            };
            if !self.opts.keep_obj {
                let _ = std::fs::remove_file(&obj_path);
            }
            let used = res?;
            if let Some(v) = linked(obj_hash) {
                self.put(link_key, v);
            }
            rep.linked = true;
            tm.lap("link", used);
        }
        if let Some(cache) = edits && let Some(root) = self.ctx.map.inputs.first() {
            pending.write(cache, root);
        }
        if let Some(cache) = edits && rep.fns_hit == 0 && let Some(sites) = a.inl.editable.get() {
            let image = (cfg!(unix) && rep.linked && !self.opts.keep_obj && self.opts.linker.is_none()).then_some(output);
            cache.save(src, &obj, sites, &a.inl.literal_offsets.lock().unwrap(), image);
        }
        // (a skipped link: `--keep-obj` still finds the object, and one left by an earlier `--keep-obj` or by an
        // older zustc goes)
        if same {
            if !self.opts.keep_obj {
                let _ = std::fs::remove_file(&obj_path);
            } else if !std::fs::read(&obj_path).is_ok_and(|old| old == obj) {
                crate::fsw::write(&obj_path, &obj).map_err(|e| e.to_string())?;
            }
        }
        if self.opts.time {
            eprintln!("  {:<10} {:>8.2} ms", "total", (now_ns() - tm.start) as f64 / 1e6);
        }
        self.drop_done(a);
        Ok(rep)
    }
}

impl Analysis {
    fn archive_fn(&self, id: usize) -> bool {
        self.archive && self.prog.item_of[id].is_some_and(|it| self.archive_export(it))
    }

    fn archive_export(&self, item: u32) -> bool {
        if !self.archive || item >= self.prog.prelude_from || self.ext_items[item as usize] {
            return false;
        }
        let item = &self.items[item as usize];
        let text = &self.src[item.start..item.end];
        leading_pub(text).is_some_and(|at| !crate::cfg::trim_trivia(&text[at + 3..]).starts_with('('))
    }
}

/// Start a fresh archive so removed members cannot survive a rebuild. Replace
/// the output only once the archiver has produced a complete file.
/// The hash of an object, for skipping an unchanged link. Every build that links hashes its whole object, so this
/// takes four independent multiply-rotate lanes of 8 bytes each (about half the instructions of KeyHasher's two
/// mixes per word); the lanes, the tail and the length then go through KeyHasher. Not cryptographic: the object
/// is zustc's own output.
/// The first line of b and what follows it, without the newline
fn split_line(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let nl = memchr::memchr(b'\n', b)?;
    Some((&b[..nl], &b[nl + 1..]))
}

/// The macro spans of a crate's expansion cache (`<crate>.prep`), as its writer puts them after the key (and the proc
/// locations' header): a line of the two lengths, `{own} {interface}`, then the own text's spans and the interface's in
/// their byte form (MacroSpans::to_bytes, nothing for none). Those and what follows them
fn prep_spans(b: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let (line, rest) = split_line(b)?;
    let (own, stub) = std::str::from_utf8(line).ok()?.split_once(' ')?;
    let (own, stub): (usize, usize) = (own.parse().ok()?, stub.parse().ok()?);
    let end = own.checked_add(stub)?;
    Some((rest.get(..own)?, rest.get(own..end)?, rest.get(end..)?))
}

/// The interface part of a crate's expansion cache (`<crate>.prep`), read without the crate's own text (megabytes,
/// which a dependency not compiled here does not need): the interface and its spans, the macros it exports, and
/// where the own text is in the file. None unless the file is pkey's, read as the whole is (the header after the key
/// with proc locations alone, proc_header; with macro spans, spans)
struct PrepIface {
    stub: String,
    stub_spans: Option<crate::macro_spans::MacroSpans>,
    /// (the interface's spans when they hold proc-macro locations alone (the places of diagnostics) and are large:
    /// decoded on a thread of their own while the next crates are prepared, LateSpans)
    late_spans: Option<LateSpans>,
    exports: String,
    own_at: u64,
    own_len: usize,
}

/// A dependency's interface spans being decoded on a thread (read_prep_iface): taken before anything reads the
/// interfaces' spans (precise_fp, ws_source)
struct LateSpans {
    path: std::path::PathBuf,
    decoding: std::thread::JoinHandle<Option<crate::macro_spans::MacroSpans>>,
}

/// compile_object's error when the prediction its analysis was made of missed (settle_speculation): never shown,
/// analyze_then drops it with the analysis
const SPEC_MISSED: &str = "the predicted preparation missed";

/// (an interface's spans of at least this many bytes are decoded on a thread, LateSpans)
const LATE_SPANS_BYTES: usize = 64 << 10;

fn read_prep_iface(path: &std::path::Path, pkey: &[u8], proc_header: bool, spans: bool, stub_wanted: bool) -> Option<PrepIface> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut read_at = |at: u64, n: usize| read_part(&mut f, at, n);
    let head = read_at(0, len.min(4096) as usize)?;
    let (k, rest) = split_line(&head)?;
    if k != pkey {
        return None;
    }
    let (has_spans, rest) = if proc_header {
        rest.strip_prefix(b"proc locations\n").map_or((false, rest), |rest| (true, rest))
    } else {
        (spans, rest)
    };
    // (the spans' lengths, the own text's spans (not read) and the interface's)
    let mut at = (head.len() - rest.len()) as u64;
    let (mut stub_spans, mut late_spans) = (None, None);
    if has_spans {
        let (line, after) = split_line(rest)?;
        let (own, stub) = std::str::from_utf8(line).ok()?.split_once(' ')?;
        let (own, stub): (u64, usize) = (own.parse().ok()?, stub.parse().ok()?);
        at += (rest.len() - after.len()) as u64;
        // (not read when the interface is not: a crate whose dependents are built from its own text)
        if stub > 0 && stub_wanted {
            let b = std::sync::Arc::new(read_at(at + own, stub)?);
            let late = proc_header && stub >= LATE_SPANS_BYTES;
            let decoding = late.then(|| {
                let b = b.clone();
                std::thread::Builder::new().name("spans".into()).spawn(move || crate::macro_spans::MacroSpans::from_bytes(&b)).ok()
            }).flatten();
            match decoding {
                Some(decoding) => late_spans = Some(LateSpans { path: path.to_path_buf(), decoding }),
                None => stub_spans = Some(crate::macro_spans::MacroSpans::from_bytes(&b)?),
            }
        }
        at += own + stub as u64;
    }
    let lens = read_at(at, len.checked_sub(at)?.min(48) as usize)?;
    let (own_len, after) = split_line(&lens)?;
    let (exports_len, after) = split_line(after)?;
    let own_len: usize = std::str::from_utf8(own_len).ok()?.parse().ok()?;
    let exports_len: usize = std::str::from_utf8(exports_len).ok()?.parse().ok()?;
    let own_at = at + (lens.len() - after.len()) as u64;
    let rest_at = own_at.checked_add(own_len as u64)?;
    let rest = String::from_utf8(read_at(rest_at, len.checked_sub(rest_at)? as usize)?).ok()?;
    let exports_start = rest.len().checked_sub(exports_len)?;
    if !rest.is_char_boundary(exports_start) {
        return None;
    }
    let exports = rest[exports_start..].to_string();
    let mut stub = rest;
    stub.truncate(exports_start);
    Some(PrepIface { stub, stub_spans, late_spans, exports, own_at, own_len })
}

/// n bytes of f from at
fn read_part(f: &mut std::fs::File, at: u64, n: usize) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut b = vec![0u8; n];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

/// The own texts of the crates prepared for a build (own_v), with those of the dependencies whose expansion cache
/// gave only their interface (read_prep_iface): where they are, read when asked, and the cache's key, which tells
/// the text as its text_key would
#[derive(Default)]
struct OwnTexts {
    lazy: Vec<Option<(std::path::PathBuf, u64, usize)>>,
    keys: Vec<Option<String>>,
}

impl OwnTexts {
    fn new(n: usize) -> Self {
        OwnTexts { lazy: vec![None; n], keys: vec![None; n] }
    }

    /// The own text of crate j (own: own_v[j]'s)
    fn text<'a>(&self, own: &'a str, j: usize) -> std::borrow::Cow<'a, str> {
        let Some((path, at, len)) = &self.lazy[j] else { return std::borrow::Cow::Borrowed(own) };
        let read = std::fs::File::open(path.as_path()).ok().and_then(|mut f| read_part(&mut f, *at, *len));
        // (the file changed under the build: its own text is not this one's, as an error)
        std::borrow::Cow::Owned(read.and_then(|b| String::from_utf8(b).ok()).unwrap_or_else(|| {
            panic!("internal: the expansion cache {} changed while it was read", path.display())
        }))
    }

    /// A key of crate j's own text (own: own_v[j]'s), for kept_text_by: by its expansion's cache key, without
    /// reading it, when it was kept or made under one
    fn key(&self, own: &str, j: usize) -> Key {
        match &self.keys[j] {
            Some(k) => {
                let mut h = KeyHasher::new();
                h.add("expansion");
                h.add(k);
                h.finish()
            }
            None => crate::key::text_key(own.as_bytes()),
        }
    }
}

fn object_hash(b: &[u8]) -> crate::key::Key {
    crate::key::text_key(b)
}

fn write_archive(obj: &std::path::Path, output: &std::path::Path) -> R<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let obj = std::path::absolute(obj).map_err(|e| e.to_string())?;
    let output = std::path::absolute(output).map_err(|e| e.to_string())?;
    let parent = output.parent().ok_or("archive output has no parent directory")?;
    let dir = loop {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = parent.join(format!(".zust-archive-{}-{serial}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => break dir,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    };
    let temp = dir.join("archive.a");
    let result = (|| {
        let status = std::process::Command::new("ar").arg("crs").arg(&temp).arg(&obj).status()
            .map_err(|e| format!("failed to run ar: {e}"))?;
        if !status.success() {
            return Err(format!("ar failed: {status}"));
        }
        // (the old archive removed first: crate::fsw)
        let _ = std::fs::remove_file(&output);
        std::fs::rename(&temp, &output).map_err(|e| format!("{}: {e}", output.display()))
    })();
    let _ = std::fs::remove_file(&temp);
    let _ = std::fs::remove_dir(&dir);
    result
}

/// A cached Blob whose places are only its trap table's (Blob::trap_base), made where its item started at `from`, for
/// an item that now starts at `to`: each line moved by as much, as compiling it again would count it (the start plus
/// the place in the item, the crate mark's bits off, at most 16 bits). False where a line cannot be told: one cut to 16
/// bits for an item that moved up, a line 0 that may be a place at the item's start, another crate's mark
fn shift_trap_lines(b: &mut Blob, from: u32, to: u32) -> bool {
    if from >> 20 != to >> 20 {
        return false;
    }
    let (f, t) = ((from & 0xFFFFF) as i64, (to & 0xFFFFF) as i64);
    let mut traps = b.traps.clone();
    for e in traps.iter_mut() {
        let line = ((e.1 >> 11) & 0xFFFF) as i64;
        // (no line: a place a `#[track_caller]` fn's caller gives; with an item at the first line, one at its start too)
        if line == 0 {
            if f == 0 {
                return false;
            }
            continue;
        }
        let moved = if line < 0xFFFF {
            let rel = line - f;
            if rel < 0 {
                return false;
            }
            ((t + rel) & 0xFFFFF).min(0xFFFF)
        } else if t >= f {
            0xFFFF
        } else {
            return false;
        };
        e.1 = (e.1 & !(0xFFFF << 11)) | ((moved as u32) << 11);
    }
    b.traps = traps;
    b.trap_base = Some(to);
    true
}

/// A body without a concrete caller is checked speculatively. Only
/// propagate established obligations and ownership errors. A failed
/// lowering, incomplete name resolution, or missing inference context
/// here need not be a source error (e.g. asm or a DST coercion).
fn definitive_body_error(error: &str) -> bool {
    let message = error.split_once(": ").map_or(error, |(_, message)| message);
    if let Some(types) = message.strip_prefix("mismatched types: expected `")
        && let Some((expected, found)) = types.split_once("`, found `")
    {
        let found = found.split('`').next().unwrap_or("");
        // Generic placeholders, region subtyping, unsizing and local
        // aliases need the caller context before rejecting a coercion.
        return ![expected, found].iter().any(|ty| ty.contains(['#', '\'', '[', '(', '*']))
            && (expected.strip_prefix('&') == Some(found)
                || expected.contains('<') && found.contains('<')
                || crate::types::Ty::prim(expected).is_some());
    }
    ["(E0275)", "(E0277)", "(E0284)", "(E0373)", "(E0505)", "(E0512)", "(E0700)", "(E0716)", "(E0803)"]
        .iter().any(|code| message.ends_with(code))
        || message.starts_with("use of moved value")
        || message.starts_with("cannot move out of")
        || message.starts_with("lifetime may not live long enough")
        || message.starts_with("implementation of `") && message.contains("is not general enough")
        || message.starts_with("expected a `Fn") && message.contains("its bounds give it for one lifetime only")
}

/// Reachability controls what is linked. The rest of this crate still
/// needs type and borrow checks. Reuse the build's instances so bodies
/// which contributed code aren't checked twice, and use the same
/// placeholders as check for generics that were never instantiated.
fn check_unlinked(a: &Analysis, insts: &Mutex<Insts>, emitted: &FxMap<u32, Blob>) -> R<()> {
    let mut wave: Vec<_> = (0..a.prog.names.len() as u32)
        .filter(|&id| a.prog.item_of[id as usize].is_some_and(|i| i < a.prog.prelude_from)
            && !a.is_ext(id) && concrete(&a.prog, id as usize) && !emitted.contains_key(&id))
        .collect();
    let mut checked = FxSet::default();
    let mut mode = acg::Inline::default();
    mode.check_only = true;
    for generic in [false, true] {
        if generic {
            wave = placeholder_wave(a, insts, false, None);
        }
        let mut depth = 0;
        while !wave.is_empty() {
            for id in wave.drain(..) {
                if checked.insert(id) && !emitted.contains_key(&id) {
                    if let Err(error) = compile_body(a, insts, id, &mode)
                        && definitive_body_error(&error)
                    {
                        return Err(error);
                    }
                }
            }
            let mut g = insts.lock().unwrap();
            wave = std::mem::take(&mut g.pending);
            if generic {
                // As in check_bodies, follow closures but don't recursively
                // instantiate generic callees with placeholder arguments.
                depth += 1;
                wave.retain(|&id| depth < 4 && a.prog.closures.contains_key(&g.body_of(id)));
            }
        }
    }
    Ok(())
}

/// Compiles one fn (instance)
fn compile_id(a: &Analysis, insts: &Mutex<Insts>, id: u32) -> R<Blob> {
    compile_id_req(a, insts, id).map(|r| r.0)
}


/// References from live code and static initializers can alternate: a static's vtable method
/// may use another static. Keep following them when a newly discovered function has been compiled.
#[derive(Default)]
struct ObjectGraph {
    functions: FxSet<u32>,
    statics: FxMap<u32, crate::ast_consteval::DataVal>,
    /// A reference copied from another static points at its original backing data.
    copied_refs: FxMap<u32, (u32, usize, i64)>,
    vtables: FxMap<crate::ast_consteval::StaticVtable, Vec<u32>>,
    /// A library's statics taken as roots only because a dependent's code may name them: one that cannot be
    /// evaluated is left out (it is an error where this crate's code names it, as it was)
    unnamed_roots: FxSet<u32>,
}

impl ObjectGraph {
    fn follow(&mut self, a: &Analysis, ctx: &CrateCtx, insts: &Mutex<Insts>, blobs: &FxMap<u32, Blob>, mut functions: Vec<u32>, mut statics: Vec<u32>) -> R<Vec<u32>> {
        let mut missing = vec![];
        loop {
            while let Some(ci) = statics.pop() {
                if self.statics.contains_key(&ci) || a.is_ext_static(ci) {
                    continue;
                }
                let c = &a.prog.consts[ci as usize];
                if c.expr.starts_with(crate::parse::EXTERN_STATIC_SYM) || matches!(c.name.as_str(), "__EXR_TRAP_TABLE" | "__EXR_EXE_TABLE")
                    || (ctx.lib.is_some() && matches!(c.name.as_str(), "__EXR_CALLER" | "__EXR_CALLER_TAB")) {
                    continue;
                }
                let root = self.unnamed_roots.remove(&ci);
                match self.read_static(a, insts, ci, &mut statics, &mut functions) {
                    Ok(()) => {}
                    Err(_) if root => {}
                    Err(e) => return Err(format!("in static `{}`: {e}", c.name)),
                }
            }
            let Some(f) = functions.pop() else { break };
            if !self.functions.insert(f) {
                continue;
            }
            let Some(b) = blobs.get(&f) else {
                if f as usize >= a.prog.names.len() || (concrete(&a.prog, f as usize) && !a.is_ext(f)) {
                    missing.push(f);
                }
                continue;
            };
            for r in &b.relocs {
                match r.target {
                    Target::Func(f) if f != u32::MAX && acg::vt_lit(f).is_none() => functions.push(f),
                    Target::Static(ci) => statics.push(ci),
                    _ => {}
                }
            }
            functions.extend(b.vtables.iter().flatten().copied().filter(|&f| f != u32::MAX && acg::vt_lit(f).is_none()));
            functions.extend(b.data_fns());
            statics.extend(b.data_statics());
        }
        for f in &missing {
            self.functions.remove(f);
        }
        Ok(missing)
    }

    fn read_static(&mut self, a: &Analysis, insts: &Mutex<Insts>, ci: u32, statics: &mut Vec<u32>, functions: &mut Vec<u32>) -> R<()> {
        use crate::ast_consteval::DRef;
        let c = &a.prog.consts[ci as usize];
        let expr = crate::parse::parse_expr(&c.expr)?;
        if let Some((owner, steps, offset, value)) = crate::ast_consteval::copied_static_ref(&a.prog, &expr, c.ty) {
            statics.push(owner);
            self.copied_refs.insert(ci, (owner, steps, offset));
            self.statics.insert(ci, value);
            return Ok(());
        }
        let mut value = crate::ast_consteval::eval(&a.prog, &expr, c.ty).or_else(|err| {
            let target = acg::static_function(&a.prog, insts, &a.inl, &expr, c.ty).ok_or(err)?;
            crate::ast_consteval::eval_with_instances(&a.prog, &expr, c.ty, vec![target], vec![])
        })?;
        let mut data = vec![&mut value];
        while let Some(d) = data.pop() {
            for (_, r) in &mut d.relocs {
                match r {
                    DRef::FuncInst(base, arguments) => {
                        let id = insts.lock().unwrap().request(&a.prog, *base, std::mem::take(arguments))?;
                        functions.push(id);
                        *r = DRef::Func(id);
                    }
                    DRef::Anon(inner) => data.push(inner),
                    DRef::Static(c, _) => statics.push(*c),
                    DRef::Func(f) => functions.push(*f),
                    DRef::Vtable(vt) if !self.vtables.contains_key(vt) => {
                        let entries = acg::static_vtable(&a.prog, insts, &a.inl, *vt)?;
                        functions.extend(entries.iter().copied().filter(|&f| f != u32::MAX && acg::vt_lit(f).is_none()));
                        self.vtables.insert(*vt, entries);
                    }
                    DRef::Vtable(..) => {}
                }
            }
        }
        self.statics.insert(ci, value);
        Ok(())
    }
}

/// ICF compares the same machine code on each pass. Assign equal byte
/// strings the same ID once. Code with no peer can never fold, regardless
/// of which callees were made equivalent by the preceding pass.
fn code_groups<'a>(code: impl ExactSizeIterator<Item = &'a [u8]>) -> Vec<Option<usize>> {
    let mut groups = vec![None; code.len()];
    let mut first = FxMap::default();
    first.reserve(code.len());
    for (i, bytes) in code.enumerate() {
        let j = *first.entry(bytes).or_insert(i);
        if i != j {
            groups[j] = Some(j);
            groups[i] = Some(j);
        }
    }
    groups
}

fn fold_instances(
    prog: &Program, insts: &Insts, blobs: &FxMap<u32, Blob>, mut order: Vec<u32>,
) -> (Vec<u32>, FxMap<u32, u32>) {
    let sym_of = |id: u32| insts.get(id).unwrap().sig.symbol.as_str();
    order.sort_by(|a, b| sym_of(*a).cmp(sym_of(*b)));
    // Instances that become the same machine code are emitted only once (ICF)
    let mut fold: FxMap<u32, u32> = FxMap::default();
    let groups = code_groups(order.iter().map(|id| blobs[id].code.as_slice()));
    // The code group and the signature are independent of the fold map.
    let mut sigs = vec![];
    let candidates: Vec<_> = order.iter().zip(groups).filter_map(|(&iid, group)| {
        let start = sigs.len();
        sigs.extend_from_slice(&group?.to_le_bytes());
        sig_key(&acg::clif_sig(prog, &insts.get(iid).unwrap().sig), &mut sigs);
        Some((iid, start..sigs.len()))
    }).collect();
    for _ in 0..4 {
        let canon = |f: u32, fold: &FxMap<u32, u32>| *fold.get(&f).unwrap_or(&f);
        let mut seen: HashMap<Vec<u8>, u32> = HashMap::default();
        let mut changed = false;
        seen.reserve(candidates.len().saturating_sub(fold.len()));
        for &(iid, ref span) in &candidates {
            if fold.contains_key(&iid) {
                continue;
            }
            let b = &blobs[&iid];
            let sig = &sigs[span.clone()];
            let mut key = Vec::with_capacity(64 + sig.len() + 24 * b.relocs.len());
            key.extend_from_slice(sig);
            for r in &b.relocs {
                key.extend_from_slice(&r.offset.to_le_bytes());
                key.push(r.kind);
                key.extend_from_slice(&r.addend.to_le_bytes());
                match r.target {
                    Target::Func(f) => {
                        key.push(0);
                        key.extend_from_slice(&canon(f, &fold).to_le_bytes());
                    }
                    Target::SelfOffset(o) => {
                        key.push(1);
                        key.extend_from_slice(&o.to_le_bytes());
                    }
                    Target::Data(k) => {
                        key.push(2);
                        data_key(b, k, &mut key);
                    }
                    Target::Static(c) => {
                        key.push(3);
                        key.extend_from_slice(&c.to_le_bytes());
                    }
                    Target::Sym(ref n) => {
                        key.push(5);
                        key.extend_from_slice(n.as_bytes());
                    }
                    Target::Vtable(k) => {
                        key.push(4);
                        for &f in &b.vtables[k as usize] {
                            key.extend_from_slice(&canon(f, &fold).to_le_bytes());
                        }
                        key.push(0xFF);
                    }
                }
            }
            for &(o, i, mi) in &b.traps {
                key.extend_from_slice(&o.to_le_bytes());
                key.extend_from_slice(&i.to_le_bytes());
                if mi != u32::MAX {
                    key.extend_from_slice(&b.datas[mi as usize]);
                }
                key.push(0xFE);
            }
            match seen.get(&key) {
                Some(&r) => {
                    fold.insert(iid, r);
                    changed = true;
                }
                None => {
                    seen.insert(key, iid);
                }
            }
        }
        if !changed {
            break;
        }
    }
    order.retain(|i| !fold.contains_key(i));
    (order, fold)
}

fn emit_object(a: &Analysis, ctx: &CrateCtx, insts: &Insts, user_live: &[u32], blobs: &mut FxMap<u32, Blob>, mut graph: ObjectGraph, (writer, used_statics, layout): (Option<ModuleWriter>, &[u32], image::Layout)) -> R<(Vec<u8>, Vec<WasmFn>, Vec<DataDef>)> {
    let prog = &a.prog;
    let sym_of = |id: u32| -> &str {
        insts.symbol(id).unwrap_or_else(|| &prog.sigs[id as usize].symbol)
    };
    let reach = &graph.functions;
    let mut placed: Vec<u32> = user_live.iter().copied().filter(|u| reach.contains(u) && blobs.contains_key(u)).collect();
    let order: Vec<u32> = (0..insts.instance_count() as u32).map(|i| insts.n_fns + i).filter(|i| reach.contains(i) && blobs.contains_key(i)).collect();
    let (order, fold) = layout.order(order, |ids| fold_instances(prog, insts, blobs, ids));
    let resolve = |mut f: u32| {
        while let Some(&n) = fold.get(&f) {
            f = n;
        }
        f
    };
    placed.extend(order.iter().copied());
    let mut import_names = FxMap::default();
    let mut import_wrappers = vec![];
    if a.target.is_wasm() && let Some(backend) = a.cl {
        let mut imports: Vec<_> = reach.iter().filter_map(|&id| {
            let sig = prog.sigs.get(id as usize)?;
            (sig.is_extern && (sig.variadic || crate::ir::wasm_import_name(&sig.symbol).1 != sig.symbol)).then_some((id, sig))
        }).collect();
        imports.sort_unstable_by_key(|(id, _)| *id);
        for (id, sig) in imports {
            if let Some(wrapper) = wasm_c_wrapper(prog, sig, backend, prog.opt, WasmCBoundary::Import(id))? {
                import_names.insert(id, wrapper.0.clone());
                import_wrappers.push(wrapper);
            }
        }
    }
    let fname = |f: u32| -> String {
        let f = resolve(f);
        import_names.get(&f).cloned().unwrap_or_else(|| sym_of(f).to_string())
    };
    // statics: those referenced from code (and those referenced from their initial values)
    let mut datas: Vec<DataDef> = vec![];
    let mut shared_thread_statics = vec![];
    let mut anon: HashMap<Vec<u8>, String> = HashMap::default();
    let mut anon_data = |bytes: &[u8], datas: &mut Vec<DataDef>| -> String {
        if let Some(n) = anon.get(&bytes.to_vec()) {
            return n.clone();
        }
        let n = format!(".Lxd{}", anon.len());
        anon.insert(bytes.to_vec(), n.clone());
        datas.push((n.clone(), bytes.to_vec(), vec![], false));
        n
    };
    // (a library's panic table is exported as `_xT_<name>`: the executable's table points to it)
    let static_name = |ci: u32| match (&ctx.lib, prog.consts[ci as usize].name.as_str()) {
        // (a static of an extern block: the linked program's symbol)
        _ if prog.consts[ci as usize].expr.starts_with(crate::parse::EXTERN_STATIC_SYM) => {
            crate::parse::extern_static(&prog.consts[ci as usize].expr).map_or_else(String::new, |x| x.1.to_string())
        }
        (Some(l), "__EXR_TRAP_TABLE") => format!("_xT_{l}"),
        (None, "__EXR_TRAP_TABLE") | (_, "__EXR_EXE_TABLE") => "_xT__exe".to_string(),
        _ => format!("_xS{}", prog.consts[ci as usize].name),
    };
    let mut vts: HashMap<Vec<u32>, String> = HashMap::default();
    let mut vtable_name = |vt: &[u32], datas: &mut Vec<DataDef>| -> String {
        if let Some(n) = vts.get(vt) {
            return n.clone();
        }
        let n = format!(".Lxv{}", vts.len());
        let mut rs = vec![];
        let mut bytes = vec![0u8; 8 * vt.len().max(1)];
        for (i, &f) in vt.iter().enumerate() {
            if let Some(n) = acg::vt_lit(f) {
                bytes[8 * i..8 * i + 8].copy_from_slice(&n.to_le_bytes());
                continue;
            }
            if f != u32::MAX && (reach.contains(&resolve(f)) || prog.sigs.get(f as usize).is_some_and(|s| s.is_extern) || a.is_ext(f)) {
                rs.push((8 * i as u32, fname(f), 0));
            }
        }
        datas.push((n.clone(), bytes, rs, false));
        vts.insert(vt.to_vec(), n.clone());
        n
    };
    // (anonymous data that points to more of it, by its bytes and the names of what it points to)
    let mut anon_ptr: HashMap<(Vec<u8>, Vec<(u32, String, i64)>), String> = HashMap::default();
    let mut todo: Vec<u32> = vec![];
    for u in &placed {
        for r in &blobs[u].relocs {
            if let Target::Static(c) = r.target {
                todo.push(c);
            }
        }
        todo.extend(blobs[u].data_statics());
    }
    // (an executable always emits the unwrap location that the dependency crates use)
    if ctx.lib.is_none() && !ctx.deps.is_empty() {
        todo.extend(prog.const_index.get("__EXR_CALLER").copied());
        todo.extend(prog.const_index.get("__EXR_CALLER_TAB").copied());
    }
    if a.archive || ctx.lib.is_some() {
        todo.extend(graph.statics.keys().copied());
    }
    todo.extend_from_slice(used_statics);
    todo.sort_unstable();
    todo.dedup();
    let mut done_static: FxSet<u32> = FxSet::default();
    let mut trap_table: Option<u32> = None;
    let mut nested = 0usize;
    while let Some(ci) = todo.pop() {
        if !done_static.insert(ci) {
            continue;
        }
        let c = &prog.consts[ci as usize];
        // (an extern block's static is the linked program's: nothing to place)
        if c.expr.starts_with(crate::parse::EXTERN_STATIC_SYM) {
            continue;
        }
        if c.name == "__EXR_TRAP_TABLE" {
            trap_table = Some(ci);
            continue;
        }
        // (the executable's table: in an executable, the same as __EXR_TRAP_TABLE; in a library, an external one)
        if c.name == "__EXR_EXE_TABLE" {
            if ctx.lib.is_none() {
                todo.push(trap_table_ci(prog));
            }
            continue;
        }
        // (a dependency crate's statics are in its own .o; the unwrap location (__EXR_CALLER, and its table) is the
        // executable's single one, shared by all)
        let caller = c.name == "__EXR_CALLER" || c.name == "__EXR_CALLER_TAB";
        if a.is_ext_static(ci) || (ctx.lib.is_some() && caller) {
            continue;
        }
        let dv = match graph.statics.remove(&ci) {
            Some(v) => v,
            None => crate::ast_consteval::eval_src(prog, &c.expr, c.ty).map_err(|e| format!("in static `{}`: {e}", c.name))?,
        };
        // Give the backing allocations of a reference stable symbols across
        // crates. When the initializer copies one, relocate to that symbol.
        let exported = (ctx.lib.is_some() && c.item < a.prog.prelude_from && !a.ext_items[c.item as usize])
            || (ctx.lib.is_none() && !ctx.deps.is_empty() && caller) || a.archive_export(c.item);
        // (nested anonymous data (the contents of `&[..]`) is emitted under a name)
        fn place(
            dv: crate::ast_consteval::DataVal,
            name: String,
            datas: &mut Vec<DataDef>,
            todo: &mut Vec<u32>,
            nested: &mut usize,
            backing: Option<(String, usize, bool)>,
            static_name: &dyn Fn(u32) -> String,
            fname: &dyn Fn(u32) -> String,
            vtable: &mut dyn FnMut(crate::ast_consteval::StaticVtable, &mut Vec<DataDef>) -> String,
        ) -> R<()> {
            let mut rs = vec![];
            for (off, r) in dv.relocs {
                match r {
                    crate::ast_consteval::DRef::Static(c, addend) => {
                        todo.push(c);
                        rs.push((off, static_name(c), addend as i64));
                    }
                    crate::ast_consteval::DRef::Anon(inner) => {
                        let (n, next) = if off == 0 && let Some((root, level, export)) = &backing {
                            (format!("{root}.ref.{level}"), Some((root.clone(), level + 1, *export)))
                        } else {
                            *nested += 1;
                            (format!(".Lxn{}", *nested), None)
                        };
                        let export = next.as_ref().is_some_and(|x| x.2);
                        place(inner, n.clone(), datas, todo, nested, next, static_name, fname, vtable)?;
                        if export { datas.last_mut().unwrap().3 = true; }
                        rs.push((off, n, 0));
                    }
                    crate::ast_consteval::DRef::Vtable(vt) => rs.push((off, vtable(vt, datas), 0)),
                    crate::ast_consteval::DRef::Func(f) => rs.push((off, fname(f), 0)),
                    crate::ast_consteval::DRef::FuncInst(..) => return Err("unresolved generic function in static initializer".into()),
                }
            }
            datas.push((name, dv.bytes, rs, false));
            Ok(())
        }
        let symbol = static_name(ci);
        // A zago executable and its separately compiled libraries share the native thread runtime.
        if c.item >= prog.prelude_from
            && matches!(c.name.as_str(),
                "__EXR_MAIN_THREAD" | "__EXR_MAIN_CTX" | "__EXR_TLS_KEY" | "__EXR_TLS_READY"
                    | "__EXR_NEXT_TID" | "__EXR_TLS_NEXT" | "__EXR_THREAD_HOOK" | "__EXR_ONCE_HOOK" | "__EXR_PANICKED"
                    | "__EXR_PANIC_DISPATCH" | "__EXR_PANIC_HOOK" | "__EXR_HOOK_ONCE" | "__EXR_HOOK_KEY")
        {
            shared_thread_statics.push(symbol.clone());
        }
        if let Some(&(owner, level, offset)) = graph.copied_refs.get(&ci) {
            todo.push(owner);
            let target = format!("{}.ref.{level}", static_name(owner));
            datas.push((symbol, dv.bytes, vec![(0, target, offset)], exported));
            continue;
        }
        let backing = matches!(c.ty, Ty::Ref(..)).then(|| (symbol.clone(), 0, exported));
        place(dv, symbol, &mut datas, &mut todo, &mut nested, backing, &static_name, &fname, &mut |vt, datas| vtable_name(&graph.vtables[&vt], datas))?;
        if exported { datas.last_mut().unwrap().3 = true; }
    }
    // Fns and their relocations
    let mut funcs: Vec<WasmFn> = vec![];
    let mut wasm_exports = vec![];
    let mut fn_off: Vec<(u32, u64)> = vec![];
    let mut text_end = 0u64;
    let split_library = ctx.lib.is_some() && writer.is_none();
    let mut doc_table = None;
    let mut trap_functions = Vec::new();
    let mut used_x86_helpers = FxSet::default();
    let messages = a.inl.emitted_messages.lock().unwrap();
    let mut slots = Vec::new();
    let mut literal_slots = Vec::new();
    let mut emitted = a.inl.editable.get().is_some().then(|| a.inl.emitted_literals.lock().unwrap());
    for &uid in &placed {
        let blob = blobs.get_mut(&uid).unwrap();
        let mut data_names: Vec<String> = Vec::with_capacity(blob.datas.len());
        // (the vtables are named after the data, as they were, but where data points to one)
        let mut vt_names: Vec<String> = match blob.data_syms.iter().any(|r| matches!(r.2, DataSym::Vtable(_))) {
            true => blob.vtables.iter().map(|vt| vtable_name(vt, &mut datas)).collect(),
            false => vec![],
        };
        for (k, d) in blob.datas.iter().enumerate() {
            // (data pointing to data: what it points to is before it, so it has its name. And to fns, statics and
            // vtables, by theirs)
            let mut rs: Vec<(u32, String, i64)> = blob.data_relocs.iter().filter(|r| r.0 as usize == k).map(|r| (r.1, data_names[r.2 as usize].clone(), 0)).collect();
            rs.extend(blob.data_syms.iter().filter(|r| r.0 as usize == k).map(|r| {
                match r.2 {
                    DataSym::Func(f) => (r.1, fname(f), 0),
                    DataSym::Static(c, addend) => (r.1, static_name(c), addend as i64),
                    DataSym::Vtable(v) => (r.1, vt_names[v as usize].clone(), 0),
                }
            }));
            if rs.is_empty() {
                // An editable message must own its data. Keep it out of
                // the pool even if another constant has the same bytes.
                if !messages.is_empty() && let Some(&(line, _, _)) = messages.iter().find(|&&(_, f, index)| f == uid && index == k)
                    && let Some(text) = a.inl.messages.get(&line)
                    && (if prog.opt { d == text.as_bytes() } else { *d == acg::message_data(line, text) })
                    && blob.relocs.iter().filter(|r| matches!(r.target, Target::Data(i) if i as usize == k)).count() == 1
                    && !blob.data_relocs.iter().any(|r| r.2 as usize == k)
                {
                    slots.push((line, datas.len()));
                    let name = format!(".Lxm{}", datas.len());
                    datas.push((name.clone(), d.clone(), vec![], false));
                    data_names.push(name);
                } else {
                    data_names.push(anon_data(d, &mut datas));
                }
                continue;
            }
            let n = anon_ptr.entry((d.clone(), rs)).or_insert_with_key(|(_, rs)| {
                let n = format!(".Lxp{}", datas.len());
                datas.push((n.clone(), d.clone(), rs.clone(), false));
                n
            });
            data_names.push(n.clone());
        }
        if vt_names.is_empty() {
            vt_names = blob.vtables.iter().map(|vt| vtable_name(vt, &mut datas)).collect();
        }
        let relocs: Vec<Reloc> = blob
            .relocs
            .iter()
            .map(|r| Reloc {
                offset: r.offset,
                name: match r.target {
                    Target::Func(t) => fname(t),
                    Target::SelfOffset(_) => sym_of(uid).to_string(),
                    Target::Data(k) => data_names[k as usize].clone(),
                    Target::Static(c) => static_name(c),
                    Target::Vtable(k) => vt_names[k as usize].clone(),
                    Target::Sym(ref n) => {
                        if n.starts_with("__exr_x86_") {
                            used_x86_helpers.insert(n.clone());
                        }
                        n.clone()
                    }
                },
                // (every Blob's kinds are checked where it is made: Compiled::into_blob, the cache's reader)
                kind: acg::elf_reloc_kind(r.kind).expect("a Blob's relocation kind is one of RELOC_KINDS"),
                addend: match r.target {
                    Target::SelfOffset(o) => r.addend + o as i64,
                    _ => r.addend,
                },
            })
            .collect();
        let s = &prog.sigs.get(uid as usize);
        let global = uid < insts.n_fns && (s.is_some_and(|s| s.is_main || s.export)
            || a.archive && prog.item_of[uid as usize].is_some_and(|it| a.archive_export(it)));
        let has_traps = !blob.traps.is_empty();
        if !split_library || has_traps {
            text_end = (text_end + 15) / 16 * 16;
            fn_off.push((uid, text_end));
            text_end += blob.code.len() as u64;
        }
        if split_library {
            trap_functions.push(has_traps);
        }
        if a.target.is_wasm() && (a.wasm_exports.contains(&uid) || ctx.lib.is_none() && global) {
            let export = match (s, a.cl) {
                (Some(sig), Some(backend)) => wasm_c_wrapper(prog, sig, backend, prog.opt, WasmCBoundary::Export)?,
                _ => None,
            };
            if let Some(wrapper) = export {
                wasm_exports.push(wrapper.0.clone());
                funcs.push(wrapper);
            } else {
                wasm_exports.push(sym_of(uid).to_owned());
            }
        }
        if let Some(mut spots) = emitted.as_mut().and_then(|map| map.remove(&uid)) {
            spots.retain(|&(line, _, _)| line != 0);
            if !spots.is_empty() {
                literal_slots.push((funcs.len(), spots));
            }
        }
        // The cache has been saved. Later phases only use the trap
        // records, data and function IDs, never the original code buffer.
        funcs.push((sym_of(uid).to_string(), std::mem::take(&mut blob.code), relocs, global));
    }
    funcs.extend(import_wrappers);
    // The panic trap table (same format as driver.rs)
    // (an executable with dependency crates emits the table even if it does not use it: the dependency crates' .o refer to `_xT__exe`)
    if trap_table.is_some() || ctx.lib.is_some() || !ctx.deps.is_empty() {
        let tname = match (trap_table, &ctx.lib) {
            (Some(ci), _) => static_name(ci),
            (None, Some(l)) => format!("_xT_{l}"),
            (None, None) => "_xT__exe".to_string(),
        };
        let mut bytes: Vec<u8> = vec![0; 16];
        let uv = |out: &mut Vec<u8>, mut v: u64| {
            while v >= 0x80 {
                out.push(v as u8 | 0x80);
                v >>= 7;
            }
            out.push(v as u8);
        };
        let mut msgs: Vec<Vec<u8>> = vec![];
        let mut fbytes: Vec<u8> = vec![];
        let mut nf = 0u64;
        let (mut prev_fn, mut prev_line) = (0u64, 0i64);
        for &(uid, fo) in &fn_off {
            let blob = &blobs[&uid];
            if blob.traps.is_empty() {
                continue;
            }
            nf += 1;
            // (the locations of a dependency crate's closed fns are lines in that crate's text: add the position in this source)
            let shift = a.line_shift(insts, uid) as i64;
            uv(&mut fbytes, fo - prev_fn);
            prev_fn = fo;
            uv(&mut fbytes, blob.traps.len() as u64);
            let mut prev_site = 0u64;
            for &(off, info, mi) in &blob.traps {
                let gm = if mi == u32::MAX {
                    0
                } else {
                    let b = &blob.datas[mi as usize];
                    match msgs.iter().position(|x| x == b) {
                        Some(k) => k as u64 + 1,
                        None => {
                            msgs.push(b.clone());
                            msgs.len() as u64
                        }
                    }
                };
                let (kind, mut line, col) = ((info >> 27) as u64, ((info >> 11) & 0xFFFF) as i64, (info & 0x7FF) as u64);
                if shift > 0 && line > 0 && line < PRELUDE_LINE as i64 {
                    line += shift;
                }
                uv(&mut fbytes, off as u64 - prev_site);
                prev_site = off as u64;
                uv(&mut fbytes, kind | (gm << 4));
                let d = line - prev_line;
                prev_line = line;
                uv(&mut fbytes, ((d << 1) ^ (d >> 63)) as u64);
                uv(&mut fbytes, col);
            }
        }
        // (the file map: line of the joined source → file; from PRELUDE_LINE on it is the prelude)
        // Location::caller().file() and file!() use the same runtime
        // paths. Diagnostic display paths stay relative to the crate.
        let mut segs: Vec<(u32, String, u32)> = ctx.map.segs.iter().map(|&(st, fi, first)| {
            let file = fi as usize;
            let path = ctx.standalone_path.then(|| ctx.map.path_of(file)).flatten()
                .map(|p| p.to_string_lossy().into_owned())
                .or_else(|| ctx.map.files.get(file).cloned())
                .unwrap_or_else(|| "src/main.rs".to_string());
            (st, path, first)
        }).collect();
        if segs.is_empty() {
            segs.push((1, "src/main.rs".to_string(), 1));
        }
        if a.prelude_line0 > 0 && (a.prelude_line0 as u32) < PRELUDE_LINE {
            segs.push((PRELUDE_LINE + 1, "<zustc prelude>".to_string(), 1));
        }
        uv(&mut bytes, segs.len() as u64);
        for (st, n, first) in &segs {
            uv(&mut bytes, *st as u64);
            uv(&mut bytes, *first as u64);
            uv(&mut bytes, n.len() as u64);
            bytes.extend_from_slice(n.as_bytes());
        }
        // (column shifts: (line, column, shift (zigzag)))
        uv(&mut bytes, ctx.map.colfix.len() as u64);
        for &(l, c, d) in &ctx.map.colfix {
            uv(&mut bytes, l as u64);
            uv(&mut bytes, c as u64);
            let d = d as i64;
            uv(&mut bytes, ((d << 1) ^ (d >> 63)) as u64);
        }
        uv(&mut bytes, msgs.len() as u64);
        for mb in &msgs {
            uv(&mut bytes, mb.len() as u64);
            bytes.extend_from_slice(mb);
        }
        uv(&mut bytes, nf);
        bytes.extend_from_slice(&fbytes);
        // Wasm traps do not report a machine instruction address. A table index cannot anchor this table.
        let first_function = if a.target.is_wasm() {
            None
        } else if split_library {
            trap_functions.iter().position(|trap| *trap).and_then(|index| funcs.get(index))
        } else {
            funcs.first()
        };
        let mut rs = match first_function {
            Some(f) => vec![(0u32, f.0.clone(), 0i64)],
            None => vec![],
        };
        // (an executable: at byte 8, the list of the dependency crates' tables [count, address *])
        if ctx.lib.is_none() && !ctx.deps.is_empty() {
            let mut ext = vec![0u8; 8 * (1 + ctx.deps.len())];
            ext[..8].copy_from_slice(&(ctx.deps.len() as u64).to_le_bytes());
            let ers: Vec<(u32, String, i64)> = ctx.deps.iter().enumerate().map(|(i, d)| (8 * (i as u32 + 1), format!("_xT_{d}"), 0i64)).collect();
            datas.push((".Lxext".to_string(), ext, ers, false));
            rs.push((8, ".Lxext".to_string(), 0));
        }
        // (a library's table has the crate's tag at byte 8)
        if let Some(l) = &ctx.lib {
            bytes[8..16].copy_from_slice(&(crate_tag(l) as u64).to_le_bytes());
        }
        // Standalone archives' code reads its own table, including when several archives are linked together.
        if ctx.lib.is_none() && !ctx.deps.is_empty() && !a.archive && writer.is_none() && !ctx.map.volatile {
            bytes.resize(bytes.len() + docs::PAD, 0);
            doc_table = Some((datas.len(), bytes.len()));
        }
        datas.push((tname, bytes, rs, !a.archive));
    }
    if a.target == crate::target::Target::X86_64Linux {
        // These leaf helpers use the System V calling convention. Keep them
        // local to each object that selects their prelude declarations.
        let helpers: &[(&str, &[u8])] = &[
            (
                "__exr_x86_cpuid_count",
                &[
                    0x53,                         // push rbx (callee saved)
                    0x49, 0x89, 0xd0,             // mov r8, rdx (result)
                    0x89, 0xf8,                   // mov eax, edi (leaf)
                    0x89, 0xf1,                   // mov ecx, esi (sub-leaf)
                    0x0f, 0xa2,                   // cpuid
                    0x41, 0x89, 0x00,             // mov [r8], eax
                    0x41, 0x89, 0x58, 0x04,       // mov [r8 + 4], ebx
                    0x41, 0x89, 0x48, 0x08,       // mov [r8 + 8], ecx
                    0x41, 0x89, 0x50, 0x0c,       // mov [r8 + 12], edx
                    0x5b,                         // pop rbx
                    0xc3,                         // ret
                ],
            ),
            (
                "__exr_x86_xgetbv",
                &[
                    0x89, 0xf9,                   // mov ecx, edi (register)
                    0x0f, 0x01, 0xd0,             // xgetbv
                    0x48, 0xc1, 0xe2, 0x20,       // shl rdx, 32
                    0x48, 0x09, 0xd0,             // or rax, rdx
                    0xc3,                         // ret
                ],
            ),
            (
                "__exr_x86_linux_syscall",
                &[
                    0x48, 0x89, 0xf8,             // mov rax, rdi (number)
                    0x48, 0x89, 0xf7,             // mov rdi, rsi
                    0x48, 0x89, 0xd6,             // mov rsi, rdx
                    0x48, 0x89, 0xca,             // mov rdx, rcx
                    0x4d, 0x89, 0xc2,             // mov r10, r8
                    0x4d, 0x89, 0xc8,             // mov r8, r9
                    0x4c, 0x8b, 0x4c, 0x24, 0x08, // mov r9, [rsp + 8]
                    0x0f, 0x05,                   // syscall
                    0xc3,                         // ret
                ],
            ),
            // SysV entry (target, accumulator). A tail jump leaves the
            // return address in place and returns the target's RAX directly.
            ("__exr_x86_call_rax", &[0x48, 0x89, 0xf0, 0xff, 0xe7]), // mov rax, rsi; jmp rdi
            // `mov (rdi), accumulator` or `mov rsi, (rdi)`.
            ("__exr_x86_asm_load8", &[0x8a, 0x07, 0xc3]),
            ("__exr_x86_asm_load16", &[0x66, 0x8b, 0x07, 0xc3]),
            ("__exr_x86_asm_load32", &[0x8b, 0x07, 0xc3]),
            ("__exr_x86_asm_load64", &[0x48, 0x8b, 0x07, 0xc3]),
            ("__exr_x86_asm_store8", &[0x40, 0x88, 0x37, 0xc3]),
            ("__exr_x86_asm_store16", &[0x66, 0x89, 0x37, 0xc3]),
            ("__exr_x86_asm_store32", &[0x89, 0x37, 0xc3]),
            ("__exr_x86_asm_store64", &[0x48, 0x89, 0x37, 0xc3]),
            // The port comes in DI. A write's value comes in SI; a read returns in AX.
            ("__exr_x86_asm_in8", &[0x89, 0xfa, 0xec, 0xc3]),
            ("__exr_x86_asm_in16", &[0x89, 0xfa, 0x66, 0xed, 0xc3]),
            ("__exr_x86_asm_in32", &[0x89, 0xfa, 0xed, 0xc3]),
            ("__exr_x86_asm_out8", &[0x89, 0xfa, 0x89, 0xf0, 0xee, 0xc3]),
            ("__exr_x86_asm_out16", &[0x89, 0xfa, 0x89, 0xf0, 0x66, 0xef, 0xc3]),
            ("__exr_x86_asm_out32", &[0x89, 0xfa, 0x89, 0xf0, 0xef, 0xc3]),
        ];
        for &(name, code) in helpers {
            let used = used_x86_helpers.contains(name) || prog.index.contains_key(name);
            if used && !funcs.iter().any(|f| f.0 == name) {
                funcs.push((name.to_string(), code.to_vec(), vec![], false));
            }
        }
    }
    match writer {
        Some(w) => {
            let mut output = w(&funcs, &datas)?;
            if a.target.is_wasm() {
                let sections = wasm_static_sections(a)?;
                if output.starts_with(PARTS_MAGIC) {
                    let used: Vec<_> = used_statics.iter().copied().map(static_name).collect();
                    write_part_metadata(&mut output, &sections, &wasm_exports, &used);
                } else {
                    append_wasm_sections(&mut output, sections);
                }
            }
            Ok((output, funcs, datas))
        }
        None => {
            let machine = if a.target.is_aarch64() { crate::minclif::Machine::Aarch64 } else { crate::minclif::Machine::X86_64 };
            let record = |offsets: &[usize]| {
                if let Some((index, size)) = doc_table && let Some(&offset) = offsets.get(index) {
                    let _ = a.doc_table.set((offset, size));
                }
            };
            let object = if !used_statics.is_empty() && !a.target.is_wasm() {
                let mut init = Vec::new();
                for &id in used_statics {
                    let symbol = static_name(id);
                    if let Some(i) = datas.iter().position(|data| data.0 == symbol) {
                        if datas[i].1.len() % 8 != 0 {
                            return Err(format!("invalid size for `.init_array` static `{}`", prog.consts[id as usize].name));
                        }
                        init.push(i);
                    }
                }
                let mut offsets = Vec::new();
                trap_functions.resize(funcs.len(), false);
                let obj = crate::minclif::write_elf(machine, &funcs, &datas, &shared_thread_statics,
                    split_library.then_some(trap_functions.as_slice()), (!slots.is_empty() || doc_table.is_some()).then_some(&mut offsets), &init);
                record(&offsets);
                if !slots.is_empty() {
                    *a.inl.message_offsets.lock().unwrap() = slots.into_iter().map(|(line, index)| (line, offsets[index])).collect();
                }
                obj
            } else if split_library {
                trap_functions.resize(funcs.len(), false);
                crate::minclif::write_library_object_for(machine, &funcs, &datas, &shared_thread_statics, &trap_functions)
            } else if !literal_slots.is_empty() {
                let mut positions = Vec::new();
                let obj = crate::minclif::write_elf_offsets(machine, &funcs, &datas, &shared_thread_statics, None, None, &[], Some(&mut positions));
                let mut offsets = a.inl.literal_offsets.lock().unwrap();
                for (index, spots) in literal_slots {
                    offsets.extend(spots.into_iter().map(|(l, c, offset)| (l, c, positions[index].saturating_add(offset))));
                }
                obj
            } else if !slots.is_empty() || doc_table.is_some() {
                let mut offsets = Vec::new();
                let obj = crate::minclif::write_object_with_offsets(machine, &funcs, &datas, &shared_thread_statics, &mut offsets);
                record(&offsets);
                *a.inl.message_offsets.lock().unwrap() = slots.into_iter().map(|(line, index)| (line, offsets[index])).collect();
                obj
            } else {
                crate::minclif::write_object_with_weak_data_for(machine, &funcs, &datas, &shared_thread_statics)
            };
            Ok((object, funcs, datas))
        }
    }
}

/// A signature's part of a fold key: the number of its parameters and a byte for each one's type, then its results'
/// alike. (It was the signature's Debug text, which took 8% of the instructions of the traits bench's edit build)
fn sig_key(sig: &acg::clif::Signature, key: &mut Vec<u8>) {
    use crate::ir::{Type, VBits};
    let byte = |t: Type| match t {
        Type::I8 => 0u8,
        Type::I16 => 1,
        Type::I32 => 2,
        Type::I64 => 3,
        Type::I128 => 4,
        Type::F32 => 5,
        Type::F64 => 6,
        Type::Vec(VBits::B128) => 7,
        Type::Vec(VBits::B256) => 8,
        Type::Vec(VBits::B512) => 9,
    };
    for part in [&sig.params, &sig.returns] {
        key.extend_from_slice(&(part.len() as u32).to_le_bytes());
        key.extend(part.iter().map(|p| byte(p.value_type)));
    }
}

/// ICF's key of the anonymous data k of b: its bytes after their length, then the number of pointers in it and, for
/// each, its offset and the key of the data it points to (which is before it: the recursion ends), then the number
/// of other pointers in it and, for each, its offset, its kind, and the fn or the static (as it is named: two tables
/// of fns that fold together keep their functions apart) or the vtable's slots after their number. Each part says how
/// long it is, so no two contents share a key
fn data_key(b: &Blob, k: u32, key: &mut Vec<u8>) {
    let bytes = &b.datas[k as usize];
    key.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    key.extend_from_slice(bytes);
    let n = b.data_relocs.iter().filter(|r| r.0 == k).count();
    key.extend_from_slice(&(n as u32).to_le_bytes());
    for &(_, o, t) in b.data_relocs.iter().filter(|r| r.0 == k) {
        key.extend_from_slice(&o.to_le_bytes());
        data_key(b, t, key);
    }
    let n = b.data_syms.iter().filter(|r| r.0 == k).count();
    key.extend_from_slice(&(n as u32).to_le_bytes());
    for &(_, o, t) in b.data_syms.iter().filter(|r| r.0 == k) {
        key.extend_from_slice(&o.to_le_bytes());
        match t {
            DataSym::Func(f) => {
                key.push(0);
                key.extend_from_slice(&f.to_le_bytes());
            }
            DataSym::Static(c, addend) => {
                key.push(1);
                key.extend_from_slice(&c.to_le_bytes());
                key.extend_from_slice(&addend.to_le_bytes());
            }
            DataSym::Vtable(v) => {
                key.push(2);
                let slots = &b.vtables[v as usize];
                key.extend_from_slice(&(slots.len() as u32).to_le_bytes());
                for f in slots {
                    key.extend_from_slice(&f.to_le_bytes());
                }
            }
        }
    }
}

#[cfg(test)]
mod interface_hash_tests {
    use super::*;

    const TEXT: &str = "pub mod c {\nmod a {\n    pub fn f(x: u32) -> u32 {\n        x + 1\n    }\n    pub fn g<T: Copy>(x: T) -> T {\n        x\n    }\n    pub struct S { pub v: u32 }\n    impl S {\n        pub fn get(&self) -> u32 {\n            self.v\n        }\n    }\n    impl<T> Tr for Vec<T> {\n        fn m(&self) -> u32 { 1 }\n    }\n    pub trait Tr {\n        fn m(&self) -> u32 { 0 }\n    }\n    pub(crate) fn h() -> u32 { 2 }\n    pub fn i() -> impl Copy { 3 }\n    #[inline]\n    pub fn j() -> u32 { 4 }\n    /// Doc (x).\n    pub fn d() -> u32 { 6 }\n    m! { fn k() -> u32 { 5 } }\n}\npub fn top() -> Option<u32> {\n    None\n}\n}\n";

    #[test]
    fn interface_functions_outlive_the_dependent_cache() {
        let dir = std::env::temp_dir().join(format!("zust-fn-index-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("dep.fn-index");
        let read = |src: &str, no_cache| {
            let mut s = Session::new(Options { no_cache, ..Default::default() });
            let fns = s.kept_fn_bodies(&dir, "dep", src, bodies::text_fp(src));
            assert_eq!(fns, crate::stub::fn_bodies(src));
            assert_eq!(s.kept_fn_bodies(&dir, "dep", src, bodies::text_fp(src)), fns);
            assert!(s.used.is_empty());
        };
        read(TEXT, false);
        let saved = std::fs::read(&file).unwrap();
        read(TEXT, false);
        let changed = TEXT.replace("x + 1", "x + 1000");
        read(&changed, true);
        assert_eq!(std::fs::read(&file).unwrap(), saved);
        read(&changed, false);
        assert_ne!(std::fs::read(&file).unwrap(), saved);
        let mut damaged = saved.clone();
        damaged[4] ^= 1;
        for bad in [&damaged[..], &saved[..10]] {
            std::fs::write(&file, bad).unwrap();
            read(TEXT, false);
            assert_eq!(std::fs::read(&file).unwrap(), saved);
        }
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    /// An edit the hash does not see is one the flattened items' hash does not see either; the bodies of the fns
    /// that are not generic, in a module, an impl or at the top, are left out
    #[test]
    fn sees_what_the_flattened_items_hash_sees() {
        let edits: [(&str, &str, bool); 14] = [
            ("x + 1", "x + 2", true),
            ("{ 6 }", "{ 60 }", true),
            ("self.v\n", "self.v + 0\n", true),
            ("    None\n", "    Some(1)\n", true),
            ("{ 4 }", "{ 40 }", true),
            ("        x\n", "        x.clone()\n", false),
            ("{ 1 }", "{ 2 }", false),
            ("{ 0 }", "{ 9 }", false),
            ("pub fn f(x: u32)", "pub fn f(x: u64)", false),
            ("{ 2 }", "{ 3 }", false),
            ("{ 3 }", "{ 4 }", false),
            ("pub v: u32", "pub v: u64", false),
            ("x + 1\n", "x + 1;\n        x\n", false),
            ("{ 5 }", "{ 6 }", false),
        ];
        let (g0, f0) = (interface_hash(TEXT), interface_hash_flat(TEXT));
        for (from, to, same) in edits {
            assert_eq!(TEXT.matches(from).count(), 1, "{from:?}");
            let t = TEXT.replacen(from, to, 1);
            let (g, f) = (interface_hash(&t), interface_hash_flat(&t));
            assert_eq!(g == g0, same, "{from:?} -> {to:?}");
            assert!(g != g0 || f == f0, "{from:?} -> {to:?}: the flattened items' hash sees it");
        }
    }
}

#[cfg(test)]
mod data_key_tests {
    use super::*;

    fn blob(datas: Vec<Vec<u8>>, data_relocs: Vec<(u32, u32, u32)>) -> Blob {
        Blob { datas, data_relocs, ..acg::Compiled::empty_blob() }
    }

    fn key(b: &Blob, k: u32) -> Vec<u8> {
        let mut v = vec![];
        data_key(b, k, &mut v);
        v
    }

    /// Plain data whose bytes spell another data's pointer record, and data that differ only in what they point to,
    /// have keys of their own
    #[test]
    fn distinct_data_have_distinct_keys() {
        // ("A" pointing at offset 0 to "B", against data of the bytes that key would have spelled without lengths)
        let pointing = blob(vec![b"B".to_vec(), b"A".to_vec()], vec![(1, 0, 0)]);
        let k1 = key(&pointing, 1);
        let mut spelled = b"A".to_vec();
        spelled.extend_from_slice(&[0xFD, 0, 0, 0, 0, b'B', 0xFF]);
        let plain = blob(vec![spelled], vec![]);
        assert_ne!(k1, key(&plain, 0));
        // (the same bytes pointing to different data)
        let other = blob(vec![b"C".to_vec(), b"A".to_vec()], vec![(1, 0, 0)]);
        assert_ne!(k1, key(&other, 1));
        // (the same bytes, pointing or not)
        assert_ne!(k1, key(&blob(vec![b"A".to_vec()], vec![]), 0));
        // (one pointer at another offset)
        let moved = blob(vec![b"B".to_vec(), b"A".to_vec()], vec![(1, 8, 0)]);
        assert_ne!(k1, key(&moved, 1));
        // (the same contents in another order of the list: one key)
        let reordered = blob(vec![b"x".to_vec(), b"B".to_vec(), b"A".to_vec()], vec![(2, 0, 1)]);
        assert_eq!(k1, key(&reordered, 2));
    }

    #[test]
    fn only_identical_code_can_share_a_fold_key() {
        let code: [&[u8]; 8] = [b"abc", b"abd", b"a", b"abc", b"", b"abc", b"", b"xyz"];
        assert_eq!(super::code_groups(code.into_iter()),
                   [Some(0), None, None, Some(0), Some(4), Some(0), Some(4), None]);
    }

    /// Signatures that differ in a type, or in which side a type is on, have keys of their own
    #[test]
    fn a_signature_key_tells_parameters_from_results() {
        use crate::acg::clif::{AbiParam, Signature, types};
        let k = |params: &[crate::ir::Type], returns: &[crate::ir::Type]| {
            let mut key = vec![];
            sig_key(&Signature { params: params.iter().map(|&t| AbiParam::new(t)).collect(), returns: returns.iter().map(|&t| AbiParam::new(t)).collect() }, &mut key);
            key
        };
        let all = [types::I8, types::I16, types::I32, types::I64, types::I128, types::F32, types::F64, types::V128, crate::ir::Type::Vec(crate::ir::VBits::B256), crate::ir::Type::Vec(crate::ir::VBits::B512)];
        let mut keys: Vec<Vec<u8>> = all.iter().map(|&t| k(&[t], &[])).collect();
        keys.extend(all.iter().map(|&t| k(&[], &[t])));
        keys.extend([k(&[], &[]), k(&[types::I64, types::I64], &[]), k(&[types::I64], &[types::I64]), k(&[], &[types::I64, types::I64])]);
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), n);
    }

    /// Data that differ only in the fn, static or vtable they name, or in its kind, have keys of their own
    #[test]
    fn what_data_names_is_in_its_key() {
        let with = |syms: Vec<(u32, u32, DataSym)>, vtables: Vec<Vec<u32>>| Blob { datas: vec![vec![0; 16]], data_syms: syms, vtables, ..acg::Compiled::empty_blob() };
        let plain = key(&with(vec![], vec![]), 0);
        let f3 = key(&with(vec![(0, 0, DataSym::Func(3))], vec![]), 0);
        assert_ne!(plain, f3);
        assert_ne!(f3, key(&with(vec![(0, 0, DataSym::Func(4))], vec![]), 0));
        assert_ne!(f3, key(&with(vec![(0, 8, DataSym::Func(3))], vec![]), 0));
        // (the same number as a fn, a static and a vtable's index)
        let s3 = key(&with(vec![(0, 0, DataSym::Static(3, 0))], vec![]), 0);
        assert_ne!(s3, key(&with(vec![(0, 0, DataSym::Static(3, 8))], vec![]), 0));
        let v0 = key(&with(vec![(0, 0, DataSym::Vtable(0))], vec![vec![3]]), 0);
        assert!(f3 != s3 && f3 != v0 && s3 != v0);
        // (a vtable is its slots, whatever its index in the blob)
        assert_eq!(v0, key(&with(vec![(0, 0, DataSym::Vtable(1))], vec![vec![9], vec![3]]), 0));
        assert_ne!(v0, key(&with(vec![(0, 0, DataSym::Vtable(0))], vec![vec![3, 4]]), 0));
    }
}

type WasmSection = (String, Vec<u8>);

fn used_static_roots(a: &Analysis) -> Vec<u32> {
    // Only inspect user statics. Searching the entire expanded source here
    // would rescan every dependency on an incremental build.
    a.prog.consts.iter().enumerate().filter_map(|(id, c)| {
        if c.stat.is_none() || c.item >= a.prog.prelude_from || a.is_ext_static(id as u32) {
            return None;
        }
        let item = &a.items[c.item as usize];
        let text = &a.src[item.start..item.end];
        if !a.target.is_wasm() && !link_sections(text).iter().any(|section| section == ".init_array") {
            return None;
        }
        let attrs = leading_attrs(text);
        let mut cursor = 0;
        while let Some((open, false)) = attribute_open(attrs.as_bytes(), cursor) {
            let close = attr_close(attrs.as_bytes(), open)?;
            if crate::cfg::attr_entries(&attrs[open + 1..close]).iter().any(|entry| docattrs::name_and_input(entry).0 == "used") {
                return Some(id as u32);
            }
            cursor = skip_space(attrs.as_bytes(), close + 1);
        }
        None
    }).collect()
}

/// The C ABI exposes pointers and pointer-sized integers as i32 on memory32. The Wasm backend still uses
/// i64 internally so it can check pointer arithmetic before narrowing an address for linear memory.
enum WasmCBoundary {
    Import(u32),
    Export,
}

#[derive(Clone, Copy)]
enum WasmCValue {
    Omitted,
    Scalar(Ty),
    Indirect,
}

impl WasmCValue {
    fn of(prog: &Program, ty: Ty) -> Self {
        if !ty.is_agg() {
            if acg::clif_ty(ty).is_some() { Self::Scalar(ty) } else { Self::Omitted }
        } else if prog.size_align(ty).0 == 0 {
            Self::Omitted
        } else if let Some(leaf) = acg::wasm_c_scalar(prog, ty, 24) {
            Self::Scalar(leaf)
        } else {
            Self::Indirect
        }
    }

    fn wire(self) -> Option<crate::ir::Type> {
        use crate::ir::Type;
        match self {
            Self::Omitted => None,
            Self::Scalar(ty) if !ty.is_pointer_sized() => acg::clif_ty(ty),
            Self::Scalar(_) | Self::Indirect => Some(Type::I32),
        }
    }
}

fn wasm_c_addr_to_wire(builder: &mut crate::ir::Recorder, value: crate::ir::Value) -> crate::ir::Value {
    use crate::ir::{IntCC, Type};
    let outside_memory32 = builder.icmp_imm(IntCC::UnsignedGreaterThan, value, u32::MAX as i64);
    builder.trapnz(outside_memory32);
    builder.ireduce(Type::I32, value)
}

fn wasm_c_slot(prog: &Program, builder: &mut crate::ir::Recorder, ty: Ty) -> crate::ir::Value {
    let (size, align) = prog.size_align(ty);
    let slot = builder.create_stack_slot(size.max(1), align);
    builder.stack_addr(slot, 0)
}

fn wasm_c_wrapper(prog: &Program, sig: &crate::program::FnSig, backend: Backend, opt: bool, boundary: WasmCBoundary) -> R<Option<WasmFn>> {
    use crate::ir::{Recorder, Type};

    // C variadic imports receive one extra memory32 pointer even for an empty tail.
    let mut packed;
    let sig = if sig.variadic {
        if !matches!(boundary, WasmCBoundary::Import(_)) { return Ok(None); }
        packed = sig.clone();
        packed.params.push(Ty::Usize);
        &packed
    } else { sig };
    if !sig.foreign_abi || sig.is_main || sig.ret.is_fat() || sig.params.iter().any(|ty| ty.is_fat()) {
        return Ok(None);
    }
    if !std::iter::once(&sig.ret).chain(&sig.params).any(|ty| ty.is_agg() || ty.is_pointer_sized()) {
        return Ok(None);
    }
    let result = WasmCValue::of(prog, sig.ret);
    let params: Vec<_> = sig.params.iter().map(|&ty| (ty, WasmCValue::of(prog, ty))).collect();
    let wire_sret = matches!(result, WasmCValue::Indirect);
    let wire_params: Vec<_> = wire_sret.then_some(Type::I32).into_iter()
        .chain(params.iter().filter_map(|&(_, value)| value.wire())).collect();
    let wire_rets: Vec<_> = if wire_sret { vec![] } else { result.wire().into_iter().collect() };
    let signature = acg::clif_sig(prog, sig);
    let inner_params: Vec<_> = signature.params.iter().map(|param| param.value_type).collect();
    let inner_rets: Vec<_> = signature.returns.iter().map(|param| param.value_type).collect();
    if wire_params == inner_params && wire_rets == inner_rets
        && !params.iter().any(|(ty, value)| ty.is_agg() && matches!(value, WasmCValue::Scalar(_)))
    {
        return Ok(None);
    }

    let import = matches!(boundary, WasmCBoundary::Import(_));
    let inner_sret = sig.ret.is_agg() && inner_rets.is_empty();
    let (mut builder, call_rets) = if import {
        (Recorder::new(inner_params, inner_rets), wire_rets)
    } else {
        (Recorder::new(wire_params, wire_rets), inner_rets)
    };
    let block = builder.create_block();
    builder.switch_to_block(block);
    let callee = builder.import_function(&sig.symbol);
    let mut values = builder.func_params().into_iter();
    let mut args = Vec::with_capacity(params.len() + 1);
    let mut result_place = None;

    if import {
        if inner_sret {
            result_place = values.next();
        }
        if wire_sret {
            args.push(wasm_c_addr_to_wire(&mut builder, result_place.unwrap()));
        }
    } else if inner_sret {
        let place = if wire_sret {
            builder.uextend(Type::I64, values.next().unwrap())
        } else {
            wasm_c_slot(prog, &mut builder, sig.ret)
        };
        args.push(place);
        result_place = Some(place);
    }

    for (ty, value) in params {
        let arg = match value {
            WasmCValue::Omitted if !ty.is_agg() => continue,
            WasmCValue::Omitted if import => {
                values.next();
                continue;
            }
            WasmCValue::Omitted => wasm_c_slot(prog, &mut builder, ty),
            WasmCValue::Indirect if import => wasm_c_addr_to_wire(&mut builder, values.next().unwrap()),
            WasmCValue::Indirect => builder.uextend(Type::I64, values.next().unwrap()),
            WasmCValue::Scalar(_) if ty.is_agg() => {
                let v = values.next().unwrap();
                if import {
                    builder.load(value.wire().unwrap(), v, 0)
                } else {
                    let place = wasm_c_slot(prog, &mut builder, ty);
                    builder.store(v, place, 0);
                    place
                }
            }
            WasmCValue::Scalar(leaf) => {
                let v = values.next().unwrap();
                if !leaf.is_pointer_sized() {
                    v
                } else if !import {
                    if leaf == Ty::Isize { builder.sextend(Type::I64, v) } else { builder.uextend(Type::I64, v) }
                } else if matches!(leaf, Ty::Usize | Ty::Isize) {
                    builder.ireduce(Type::I32, v)
                } else {
                    wasm_c_addr_to_wire(&mut builder, v)
                }
            }
        };
        args.push(arg);
    }

    let mut results = builder.call(callee, &args, &call_rets);
    if let WasmCValue::Scalar(leaf) = result {
        if let Some(place) = result_place {
            if import {
                builder.store(results.pop().unwrap(), place, 0);
            } else {
                results.push(builder.load(result.wire().unwrap(), place, 0));
            }
        } else if leaf.is_pointer_sized() {
            results[0] = if !import {
                builder.ireduce(Type::I32, results[0])
            } else if leaf == Ty::Isize {
                builder.sextend(Type::I64, results[0])
            } else {
                builder.uextend(Type::I64, results[0])
            };
        }
    }
    builder.return_(&results);
    let (code, relocs, _) = crate::lower::lower(&builder, &[], opt, Some(backend))?;
    let (symbol, exported) = match boundary {
        WasmCBoundary::Import(id) => (format!(".Lxwi{id}"), false),
        WasmCBoundary::Export => (crate::ir::wasm_export_symbol(&sig.symbol), true),
    };
    Ok(Some((symbol, code, relocs, exported)))
}

fn link_sections(text: &str) -> Vec<String> {
    let mut sections = vec![];
    if !text.contains("link_section") {
        return vec![];
    }
    let attrs = leading_attrs(text).as_bytes();
    let mut cursor = skip_space(attrs, 0);
    while let Some((open, _)) = attribute_open(attrs, cursor) {
        let Some(close) = attr_close(attrs, open) else { break };
        let contents = &text[open + 1..close];
        for attr in crate::cfg::attr_entries(contents) {
            let attr = crate::cfg::blank_comments(attr);
            let attr = attr.trim();
            let attr = attr.strip_prefix("unsafe").and_then(|tail| tail.trim_start().strip_prefix('('))
                .and_then(|tail| tail.strip_suffix(')')).unwrap_or(attr);
            let Some((name, section)) = attr.split_once('=') else { continue };
            if name.trim() != "link_section" {
                continue;
            }
            let Some(section) = crate::macro_text::literal_string(section) else { continue };
            sections.push(section);
        }
        cursor = skip_space(attrs, close + 1);
    }
    sections
}

fn wasm_static_sections(a: &Analysis) -> R<Vec<WasmSection>> {
    let mut sections = vec![];
    for (id, c) in a.prog.consts.iter().enumerate() {
        if c.stat.is_none() || c.item >= a.prog.prelude_from || a.is_ext_static(id as u32) {
            continue;
        }
        let item = &a.items[c.item as usize];
        let text = &a.src[item.start..item.end];
        for section in link_sections(text) {
            let data = crate::ast_consteval::eval_src(&a.prog, &c.expr, c.ty)
                .map_err(|error| format!("in static `{}`: {error}", c.name))?;
            if !data.relocs.is_empty() {
                return Err(format!("in static `{}`: statics with a custom link_section on Wasm must contain only bytes", c.name));
            }
            sections.push((section, data.bytes));
        }
    }
    Ok(sections)
}

fn wasm_bytes(out: &mut Vec<u8>, data: &[u8]) {
    crate::build_cache::put_uv(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn write_part_metadata(out: &mut Vec<u8>, sections: &[WasmSection], exports: &[String], used: &[String]) {
    use crate::build_cache::put_uv as uv;
    uv(out, sections.len() as u64);
    for (name, data) in sections {
        wasm_bytes(out, name.as_bytes());
        wasm_bytes(out, data);
    }
    uv(out, exports.len() as u64);
    for name in exports {
        wasm_bytes(out, name.as_bytes());
    }
    uv(out, used.len() as u64);
    for name in used {
        wasm_bytes(out, name.as_bytes());
    }
}

fn append_wasm_sections(out: &mut Vec<u8>, sections: Vec<WasmSection>) {
    let mut by_name = FxMap::<String, usize>::default();
    let mut combined: Vec<WasmSection> = vec![];
    for (name, bytes) in sections {
        if let Some(&index) = by_name.get(&name) {
            combined[index].1.extend(bytes);
        } else {
            by_name.insert(name.clone(), combined.len());
            combined.push((name, bytes));
        }
    }
    for (name, bytes) in combined {
        let mut payload = vec![];
        wasm_bytes(&mut payload, name.as_bytes());
        payload.extend(bytes);
        out.push(0);
        wasm_bytes(out, &payload);
    }
}

/// A wasm32 crate's object: the functions and data of the module it is a part of, as `w(&funcs, &datas)` takes them
/// (the module writer's arguments), for a bin's "link" to write the module whole
fn write_parts(funcs: &[(String, Vec<u8>, Vec<Reloc>, bool)], datas: &[DataDef]) -> Result<Vec<u8>, String> {
    use self::wasm_bytes as bytes;
    use crate::build_cache::put_uv as uv;
    let zz = |v: i64| ((v << 1) ^ (v >> 63)) as u64;
    let mut out = PARTS_MAGIC.to_vec();
    uv(&mut out, funcs.len() as u64);
    for (n, code, rs, g) in funcs {
        bytes(&mut out, n.as_bytes());
        bytes(&mut out, code);
        uv(&mut out, rs.len() as u64);
        for r in rs {
            uv(&mut out, r.offset as u64);
            bytes(&mut out, r.name.as_bytes());
            uv(&mut out, r.kind as u64);
            uv(&mut out, zz(r.addend));
        }
        out.push(*g as u8);
    }
    uv(&mut out, datas.len() as u64);
    for (n, d, rs, g) in datas {
        bytes(&mut out, n.as_bytes());
        bytes(&mut out, d);
        uv(&mut out, rs.len() as u64);
        for (o, rn, a) in rs {
            uv(&mut out, *o as u64);
            bytes(&mut out, rn.as_bytes());
            uv(&mut out, zz(*a));
        }
        out.push(*g as u8);
    }
    Ok(out)
}

const PARTS_MAGIC: &[u8] = b"zust-wasm-parts 1\n";

type WasmFn = (String, Vec<u8>, Vec<Reloc>, bool);

struct Parts {
    funcs: Vec<WasmFn>,
    datas: Vec<DataDef>,
    sections: Vec<WasmSection>,
    exports: Option<FxSet<String>>,
    used: Vec<String>,
}

fn read_parts(d: &[u8]) -> Option<Parts> {
    let d = d.strip_prefix(PARTS_MAGIC)?;
    let mut r = crate::build_cache::Rd { d, pos: 0 };
    let unzz = |v: u64| ((v >> 1) as i64) ^ -((v & 1) as i64);
    let s = |r: &mut crate::build_cache::Rd| -> Option<String> {
        let n = r.uv()? as usize;
        Some(String::from_utf8_lossy(r.take(n)?).into_owned())
    };
    let mut funcs = vec![];
    for _ in 0..r.uv()? {
        let n = s(&mut r)?;
        let cl = r.uv()? as usize;
        let code = r.take(cl)?.to_vec();
        let mut rs = vec![];
        for _ in 0..r.uv()? {
            let offset = r.uv()? as u32;
            let name = s(&mut r)?;
            let kind = r.uv()? as u32;
            let addend = unzz(r.uv()?);
            rs.push(Reloc { offset, name, kind, addend });
        }
        funcs.push((n, code, rs, r.u8()? != 0));
    }
    let mut datas = vec![];
    for _ in 0..r.uv()? {
        let n = s(&mut r)?;
        let dl = r.uv()? as usize;
        let bytes = r.take(dl)?.to_vec();
        let mut rs = vec![];
        for _ in 0..r.uv()? {
            let o = r.uv()? as u32;
            let rn = s(&mut r)?;
            rs.push((o, rn, unzz(r.uv()?)));
        }
        datas.push((n, bytes, rs, r.u8()? != 0));
    }
    let mut sections = vec![];
    if r.pos != d.len() {
        for _ in 0..r.uv()? {
            let name = s(&mut r)?;
            let len = r.uv()? as usize;
            sections.push((name, r.take(len)?.to_vec()));
        }
    }
    let exports = if r.pos == d.len() {
        None
    } else {
        let mut exports = FxSet::default();
        for _ in 0..r.uv()? {
            exports.insert(s(&mut r)?);
        }
        Some(exports)
    };
    let mut used = vec![];
    if r.pos != d.len() {
        for _ in 0..r.uv()? {
            used.push(s(&mut r)?);
        }
    }
    (r.pos == d.len()).then_some(Parts { funcs, datas, sections, exports, used })
}

/// One module's functions and data from its crates' parts. A name a crate keeps to itself (a generic instance, a
/// string's data) may be in two crates: it gets the crate's number (`name@1`), in its definition and in the
/// relocations of that crate that name it
fn merge_parts(parts: Vec<Parts>) -> R<Parts> {
    // (the global names, and which part defines each: two parts may not both define one, and a local name of the bin's
    //  part (the first) that a dependency defines globally is renamed too, so one name never has two bodies)
    let mut global_of: FxMap<String, usize> = FxMap::default();
    for (ci, part) in parts.iter().enumerate() {
        for n in part.funcs.iter().filter(|f| f.3).map(|f| &f.0)
            .chain(part.datas.iter().filter(|d| d.3).map(|d| &d.0))
        {
            if let Some(&cj) = global_of.get(n) {
                if cj != ci {
                    return Err(format!("wasm32: the symbol `{n}` is defined by two crates of the build"));
                }
            }
            global_of.insert(n.clone(), ci);
        }
    }
    let mut funcs = vec![];
    let mut datas = vec![];
    let mut sections = vec![];
    let mut used = vec![];
    for (ci, part) in parts.into_iter().enumerate() {
        let local: FxSet<String> = part.funcs.iter().filter(|f| !f.3).map(|f| f.0.clone())
            .chain(part.datas.iter().filter(|d| !d.3).map(|d| d.0.clone())).collect();
        let rn = |n: String| if local.contains(&n) && (ci > 0 || global_of.contains_key(&n)) { format!("{n}@{ci}") } else { n };
        for (n, code, rs, g) in part.funcs {
            let rs = rs.into_iter().map(|r| Reloc { name: rn(r.name), ..r }).collect();
            let exported = part.exports.as_ref().map_or(g, |exports| exports.contains(&n));
            funcs.push((rn(n), code, rs, exported));
        }
        for (n, d, rs, g) in part.datas {
            let rs = rs.into_iter().map(|(o, x, a)| (o, rn(x), a)).collect();
            datas.push((rn(n), d, rs, g));
        }
        used.extend(part.used.into_iter().map(rn));
        sections.extend(part.sections);
    }
    Ok(Parts { funcs, datas, sections, exports: None, used })
}

/// A standalone library has no executable part to provide the runtime's shared panic data.
fn wasm_library_panic_data(datas: &mut Vec<DataDef>) {
    for symbol in ["_xS__EXR_CALLER", "_xS__EXR_CALLER_TAB"] {
        if !datas.iter().any(|data| data.0 == symbol) {
            datas.push((symbol.into(), vec![0; 8], vec![], true));
        }
    }
    if datas.iter().any(|data| data.0 == "_xT__exe") {
        return;
    }
    let tables: Vec<_> = datas.iter().filter(|data| data.3 && data.0.starts_with("_xT_"))
        .enumerate().map(|(index, data)| ((8 * (index + 1)) as u32, data.0.clone(), 0)).collect();
    let mut list = vec![0; 8 * (1 + tables.len())];
    list[..8].copy_from_slice(&(tables.len() as u64).to_le_bytes());
    datas.push((".Lxlibext".into(), list, tables, false));
    // A 16-byte header followed by the four empty lists of an executable's table.
    datas.push(("_xT__exe".into(), vec![0; 20], vec![(8, ".Lxlibext".into(), 0)], true));
}

fn retain_wasm_exports(funcs: &mut Vec<WasmFn>, datas: &mut Vec<DataDef>) {
    let live = {
        let functions: FxMap<_, _> = funcs.iter().map(|f| (f.0.as_str(), &f.2)).collect();
        let data: FxMap<_, _> = datas.iter().map(|d| (d.0.as_str(), &d.2)).collect();
        let mut pending: Vec<_> = funcs.iter().filter(|f| f.3).map(|f| f.0.as_str()).collect();
        let mut live = FxSet::default();
        while let Some(symbol) = pending.pop() {
            let symbol = crate::ir::wasm_runtime_host_name(symbol).unwrap_or(symbol);
            if !live.insert(symbol) {
                continue;
            }
            if let Some(relocs) = functions.get(symbol) {
                pending.extend(relocs.iter().map(|r| r.name.as_str()));
            }
            if let Some(relocs) = data.get(symbol) {
                pending.extend(relocs.iter().map(|(_, name, _)| name.as_str()));
            }
        }
        live.into_iter().map(str::to_owned).collect::<FxSet<_>>()
    };
    funcs.retain(|f| live.contains(&f.0));
    datas.retain(|d| live.contains(&d.0));
}

fn trap_table_ci(prog: &Program) -> u32 {
    prog.const_index.get("__EXR_TRAP_TABLE").copied().unwrap_or(0)
}

/// A crate's result in a check of a workspace (Session::check_workspace)
#[derive(Clone, Debug, Default)]
pub struct CrateCheck {
    pub name: String,
    /// its errors, as `file:line:col: message`
    pub errors: Vec<String>,
    /// not checked: the dependency whose source could not be read or expanded (that one's error is in its errors)
    pub blocked_by: Option<String>,
}

/// One crate of a workspace
#[derive(Clone, Debug, Hash)]
pub struct CrateSpec {
    pub name: String,
    /// The root file (lib.rs / main.rs)
    pub root: std::path::PathBuf,
    /// The path to display (in panic and error locations)
    pub display: String,
    pub lib: bool,
    /// The Rust edition (`edition=2024`). None uses the session's edition.
    pub edition: Option<u16>,
    /// The names of the directly depended-on crates
    pub deps: Vec<String>,
    /// The dependencies this crate names otherwise: (the name it uses, the crate's name; the crate is in deps too). A
    /// Cargo dependency renamed, `common = { package = "crypto-common" }`, as rustc's `--extern common=..`: every module
    /// of this crate sees `common` as crypto_common, after its own names (as `extern crate crypto_common as common;` at
    /// its root would), and crypto_common keeps its own name everywhere else (`extern=common=crypto_common`)
    pub aliases: Vec<(String, String)>,
    /// The enabled features (`features=a,b`)
    pub features: Vec<String>,
    /// The linked output's name. On Wasm, a library with this set also emits a final module.
    pub exe: Option<String>,
    /// more cfgs (a build script's `rustc-cfg`): `name`, or `name = "value"` (`cfg=name`, `cfg=name=value`)
    pub cfgs: Vec<(String, Option<String>)>,
    /// the compile-time environment for `env!` / `option_env!` (`env=KEY=VALUE`): cargo's `CARGO_PKG_*`, `OUT_DIR`,
    /// a build script's `rustc-env`
    pub env: Vec<(String, String)>,
    /// Native archives or system archive arguments needed by executables that use this crate.
    pub native_archives: Vec<std::path::PathBuf>,
    /// The host artifact behind a proc-macro crate's stub library (`pm=PATH` or `pm-worker=EXPORTS=PATH`).
    pub proc_macro: Option<crate::pm::Artifact>,
    /// (a proc-macro crate) what its dylib was built from (zago: the hash it names it by), in the fingerprints in place
    /// of the dylib's path and time, which name the project
    pub proc_macro_key: Option<String>,
    /// (derive, inert attribute) pairs declared by this proc-macro crate.
    pub derive_helpers: Vec<(String, String)>,
    /// the crate's sources do not change (a registry package): its outputs may go to the store of outputs shared by
    /// projects (Options::store) and come from it
    pub shared: bool,
    /// `cap-lints=allow`: as rustc's `--cap-lints allow`, which cargo passes for a dependency that is not a path one
    /// (a registry or git package): no lint fails the crate. In its own text as its analysis reads it (expanded), its
    /// lint attributes' `deny` and `forbid` read as `warn` (cap_lint_levels), a level that reports nothing, and its
    /// expansion checks no lint (CfgSet::cap_lints)
    pub cap_lints: bool,
    /// `test=true`: a test crate (`zustc --test`): its `#[test]` functions with a harness for `main`
    /// (crate::test_harness). The crate's cfgs then include `test`
    pub test: bool,
}

impl CrateSpec {
    fn produces_linked_output(&self, wasm: bool) -> bool {
        !self.lib || wasm && self.exe.is_some()
    }
}

/// A value for the workspace file: `%`, `#`, whitespace and other control characters as `%XX`
pub fn ws_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '%' || c == '#' || c.is_whitespace() || c.is_control() {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn ws_unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: &u8| (*c as char).to_digit(16);
        if b[i] == b'%' {
            if let (Some(h), Some(l)) = (b.get(i + 1).and_then(hex), b.get(i + 2).and_then(hex)) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reads a workspace description file. One crate per line: `lib <name> <root file> [deps...]` / `bin <name> <root file> [deps...]`
/// (in place of a dependency, `edition=YEAR` sets the Rust edition; `features=a,b` enables features;
/// a bin's `exe=NAME` is the name of the executable; `cfg=name` / `cfg=name=value`
/// is a cfg, `env=KEY=VALUE` is a value for `env!`: `%`, `#` and whitespace in the value are `%XX` (ws_escape); `pm=PATH` is a proc-macro crate's dylib;
/// `extern=ALIAS=NAME` is the dependency NAME under the name ALIAS, a renamed dependency (CrateSpec::aliases);
/// `native-archive=PATH` adds a native archive to downstream executables; `cap-lints=allow` caps its lints
/// (CrateSpec::cap_lints))
/// (everything from `#` on is a comment; paths are relative to the description file's directory)
pub fn read_workspace(path: &std::path::Path) -> R<Vec<CrateSpec>> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let mut out: Vec<CrateSpec> = vec![];
    for (i, line) in text.lines().enumerate() {
        let line = match line.find('#') {
            Some(k) => &line[..k],
            None => line,
        };
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.is_empty() {
            continue;
        }
        if w.len() < 3 || (w[0] != "lib" && w[0] != "bin") {
            return Err(format!("{}:{}: expected `lib|bin <name> <root> [deps...]`", path.display(), i + 1));
        }
        let mut aliases: Vec<(String, String)> = vec![];
        for s in w[3..].iter().filter_map(|s| s.strip_prefix("extern=")) {
            match s.split_once('=') {
                Some((a, n)) => aliases.push((a.to_string(), n.to_string())),
                None => return Err(format!("{}:{}: expected `extern=ALIAS=NAME`, found `extern={s}`", path.display(), i + 1)),
            }
        }
        let mut deps: Vec<String> = w[3..].iter().filter(|s| !s.contains('=')).map(|s| s.to_string()).collect();
        for (_, n) in &aliases {
            if !deps.contains(n) {
                deps.push(n.clone());
            }
        }
        let edition = w[3..].iter().find_map(|s| s.strip_prefix("edition=")).map(parse_edition)
            .transpose().map_err(|e| format!("{}:{}: {e}", path.display(), i + 1))?;
        let proc_macro = if let Some(value) = w[3..].iter().find_map(|s| s.strip_prefix("pm-worker=")) {
            let (exports, p) = value.split_once('=').filter(|(exports, p)| !exports.is_empty() && !p.is_empty())
                .ok_or_else(|| format!("{}:{}: expected `pm-worker=EXPORT[,EXPORT...]=PATH`", path.display(), i + 1))?;
            let macros = ws_unescape(exports).split(',').map(|export| {
                let (name, kind) = crate::pm::Kind::parse_worker_export(export);
                (name.to_string(), kind)
            }).collect();
            Some(crate::pm::Artifact::Worker { path: dir.join(ws_unescape(p)), macros, fallback: None })
        } else {
            w[3..].iter().find_map(|s| s.strip_prefix("pm=")).map(|p| crate::pm::Artifact::Dylib(dir.join(ws_unescape(p))))
        };
        out.push(CrateSpec {
            name: w[1].to_string(),
            root: dir.join(w[2]),
            display: w[2].to_string(),
            native_archives: w[3..].iter().filter_map(|part| part.strip_prefix("native-archive=")).map(|path| {
                let path = ws_unescape(path);
                if path.starts_with("-l:") || path.strip_prefix("-l").is_some_and(|s| !s.is_empty()
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))) {
                    path.into()
                } else {
                    dir.join(path)
                }
            }).collect(),
            lib: w[0] == "lib",
            edition,
            deps,
            aliases,
            features: w[3..]
                .iter()
                .filter_map(|s| s.strip_prefix("features="))
                .flat_map(|s| s.split(','))
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .collect(),
            exe: w[3..].iter().find_map(|s| s.strip_prefix("exe=")).map(str::to_string),
            cfgs: w[3..]
                .iter()
                .filter_map(|s| s.strip_prefix("cfg="))
                .map(|s| match s.split_once('=') {
                    Some((k, v)) => (ws_unescape(k), Some(ws_unescape(v))),
                    None => (ws_unescape(s), None),
                })
                .collect(),
            env: w[3..].iter().filter_map(|s| s.strip_prefix("env=")).filter_map(|s| s.split_once('=')).map(|(k, v)| (ws_unescape(k), ws_unescape(v))).collect(),
            proc_macro,
            proc_macro_key: None, derive_helpers: vec![],
            shared: false,
            cap_lints: w[3..].contains(&"cap-lints=allow"),
            test: w[3..].contains(&"test=true"),
        });
    }
    Ok(out)
}

pub fn parse_edition(edition: &str) -> R<u16> {
    match edition {
        "2015" => Ok(2015),
        "2018" => Ok(2018),
        "2021" => Ok(2021),
        "2024" => Ok(2024),
        _ => Err(format!("unknown Rust edition `{edition}`")),
    }
}

/// The result of a workspace build (per crate)
#[derive(Clone, Debug, Default)]
pub struct WsReport {
    pub crates: Vec<(String, BuildReport)>,
    /// The number of .o files rewritten
    pub objects_written: usize,
    pub linked: usize,
    /// The crates taken from the store shared by projects (Options::store), and those put there
    pub from_store: usize,
    pub stored: usize,
    /// Whether the workspace stamp proved every crate fresh, so no crate's text was loaded
    pub from_stamp: bool,
}

#[test]
fn workspace_dependencies_resolve_in_declaration_order() {
    let path = std::env::temp_dir().join(format!("zust-dependency-index-{}.txt", std::process::id()));
    let order = |input: &str| {
        std::fs::write(&path, input).unwrap();
        let specs = read_workspace(&path).unwrap();
        topo(&specs, &crate_indices(&specs))
    };
    let result = order("bin cli main.rs wrapper\nlib wrapper wrapper.rs extern=dep=tool\nlib tool lib.rs\nbin tool tool.rs tool");
    assert_eq!(result.unwrap(), [2, 1, 0, 3]);
    assert_eq!(order("bin cli main.rs missing").unwrap_err(), "crate `cli`: unknown dependency `missing`");
    assert_eq!(order("lib a a.rs b\nlib b b.rs a").unwrap_err(), "dependency cycle at crate `a`");
    let duplicate = order("bin one main.rs\nlib one lib.rs\nbin two main.rs one");
    assert_eq!(duplicate.unwrap_err(), "crate `two`: dependency `one` is not a lib");
    std::fs::remove_file(path).unwrap();
}

// Resolve edges once, keeping the first match just as a linear search does.
// A workspace may contain a binary and a library sharing a package name.
fn crate_indices(crates: &[CrateSpec]) -> FxMap<&str, usize> {
    let mut indices = FxMap::default();
    for (i, c) in crates.iter().enumerate() {
        indices.entry(c.name.as_str()).or_insert(i);
    }
    indices
}

// A crate's complete set of dependencies is queried for hashing, preparation,
// compilation and linking. The topological order puts every input before its
// users, so one pass can union the input sets. Store bit positions in this
// order, independent of the order of the manifest or a crate's direct edges.
struct WorkspaceReach {
    words: usize,
    bits: Vec<u64>,
}

impl WorkspaceReach {
    fn new(crates: &[CrateSpec], indices: &FxMap<&str, usize>, order: &[usize]) -> Self {
        let words = crates.len().div_ceil(64);
        let mut bits = vec![0u64; crates.len() * words];
        let mut ranks = vec![0; crates.len()];
        for (rank, &i) in order.iter().enumerate() {
            ranks[i] = rank;
            let start = i * words;
            for d in &crates[i].deps {
                let j = indices[d.as_str()]; // validated by topo
                let position = ranks[j];
                bits[start + position / 64] |= 1 << (position % 64);
                for w in 0..=position / 64 {
                    bits[start + w] |= bits[j * words + w];
                }
            }
        }
        Self { words, bits }
    }

    fn ordered(&self, i: usize, order: &[usize]) -> Vec<usize> {
        let row = &self.bits[i * self.words..(i + 1) * self.words];
        let mut out = Vec::with_capacity(row.iter().map(|word| word.count_ones() as usize).sum());
        for (w, &mask) in row.iter().enumerate() {
            let mut bits = mask;
            while bits != 0 {
                out.push(order[w * 64 + bits.trailing_zeros() as usize]);
                bits &= bits - 1;
            }
        }
        out
    }
}

#[test]
fn workspace_reach_preserves_order_across_words() {
    let path = std::env::temp_dir().join(format!("zust-dependency-rows-{}.txt", std::process::id()));
    // A shared tail spans three words. The binary depends on both ends
    // directly, and the unrelated library sits between the base and its users.
    let mut input = "lib base leaf.rs\nlib other other.rs\nbin app main.rs n0 base n64\n".to_owned();
    for i in 0..130 {
        let next = if i == 129 { "base".to_owned() } else { format!("n{}", i + 1) };
        input.push_str(&format!("lib n{i} leaf.rs {next}\n"));
    }
    std::fs::write(&path, input).unwrap();
    let crates = read_workspace(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    let indices = crate_indices(&crates);
    let order = topo(&crates, &indices).unwrap();
    let reach = WorkspaceReach::new(&crates, &indices, &order);
    assert!(reach.ordered(0, &order).is_empty());
    assert!(reach.ordered(1, &order).is_empty());
    let mut expected = vec![0];
    for i in (3..crates.len()).rev() {
        assert_eq!(reach.ordered(i, &order), expected);
        expected.push(i);
    }
    assert_eq!(reach.ordered(2, &order), expected);
}

/// Sorts in dependency order (what is depended on comes first)
fn topo(crates: &[CrateSpec], indices: &FxMap<&str, usize>) -> R<Vec<usize>> {
    let mut order: Vec<usize> = vec![];
    let mut state = vec![0u8; crates.len()];
    fn visit(i: usize, crates: &[CrateSpec], indices: &FxMap<&str, usize>, state: &mut Vec<u8>, order: &mut Vec<usize>) -> R<()> {
        if state[i] == 2 {
            return Ok(());
        }
        if state[i] == 1 {
            return Err(format!("dependency cycle at crate `{}`", crates[i].name));
        }
        state[i] = 1;
        for d in &crates[i].deps {
            let &j = indices.get(d.as_str()).ok_or_else(|| format!("crate `{}`: unknown dependency `{d}`", crates[i].name))?;
            if !crates[j].lib {
                return Err(format!("crate `{}`: dependency `{d}` is not a lib", crates[i].name));
            }
            visit(j, crates, indices, state, order)?;
        }
        // (an alias names a dependency, and is a name: the flattening of the modules reads `crate:alias=name`)
        let ident = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && s != "_";
        for (a, n) in &crates[i].aliases {
            if !ident(a) || !crates[i].deps.contains(n) {
                return Err(format!("crate `{}`: `extern={a}={n}` does not name a dependency under another name", crates[i].name));
            }
        }
        state[i] = 2;
        order.push(i);
        Ok(())
    }
    for i in 0..crates.len() {
        visit(i, crates, indices, &mut state, &mut order)?;
    }
    Ok(order)
}

/// The hash of the parts of a crate's source (`pub mod name { .. }`) that affect the compilation of its users.
/// The bodies of non-generic fns are not compiled on the user's side (they are called by symbol), so only their signatures go in.
/// For generic fns, trait members, members of generic impls, `const fn` and `-> impl Trait`, the bodies too (the user's side instantiates / evaluates them),
/// and the lines too (panic locations)
/// The hash of the parts of a library that affect its users: its text, with the body of each fn that is not
/// generic (interface_hash_flat's `concrete` ones: what the users link to) as its number of lines only. It changes
/// whenever interface_hash_flat (the items of the flattened modules) does: a body is left out only where the
/// fn's text from its first token (lexer::split's item: its attributes, not the comments before it) to its `{`
/// passes interface_hash_flat's tests (no `{`, the first `fn ` its own, the first `(` past it, no `<` between, no
/// `impl ` or `const fn`; in a module, or an impl whose header has no `<`). One scan of the tokens, not the
/// flattening
pub fn interface_hash(text: &str) -> Key {
    let body = match (text.find('{'), text.rfind('}')) {
        (Some(a), Some(b)) if a < b => &text[a + 1..b],
        _ => text,
    };
    let s = body.as_bytes();
    let toks = lexer::tokenize_shared(s);
    let sym = |k: usize, c: u8| toks.get(k).is_some_and(|t| t.0 == 1 && t.2 == t.1 + 1 && s[t.1] == c);
    let word = |k: usize, w: &[u8]| toks.get(k).is_some_and(|t| t.0 == 0 && &s[t.1..t.2] == w);
    // (the token closing the bracket at k)
    let close = |k: usize| -> Option<usize> {
        let mut depth = 0i32;
        for (j, t) in toks.iter().enumerate().skip(k) {
            if t.0 == 1 {
                match s[t.1] {
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(j);
                        }
                    }
                    _ => {}
                }
            }
        }
        None
    };
    // (the bodies left out: the byte ranges of their brackets)
    let mut out: Vec<(usize, usize)> = vec![];
    // (the blocks the scan is in, a module's or an impl's (true: its fns' bodies may be left out); where the item
    // being read starts)
    let mut blocks: Vec<bool> = vec![true];
    let mut item = 0usize;
    let mut k = 0;
    while k < toks.len() {
        let t = toks[k];
        if sym(k, b'}') {
            blocks.pop();
            if blocks.is_empty() {
                // (more closed than opened: the text as it is)
                out.clear();
                break;
            }
            item = t.2;
            k += 1;
            continue;
        }
        if sym(k, b';') {
            item = t.2;
            k += 1;
            continue;
        }
        if word(k, b"mod") && toks.get(k + 1).is_some_and(|t| t.0 == 0) && sym(k + 2, b'{') {
            blocks.push(true);
            item = toks[k + 2].2;
            k += 3;
            continue;
        }
        // (an impl: its header to its `{` at the same depth)
        if word(k, b"impl") {
            let mut j = k + 1;
            while j < toks.len() && !sym(j, b'{') && !sym(j, b';') {
                if toks[j].0 == 1 && matches!(s[toks[j].1], b'(' | b'[') {
                    j = close(j).unwrap_or(toks.len());
                }
                j += 1;
            }
            if sym(j, b'{') {
                let plain = !s[item..toks[j].1].contains(&b'<') && *blocks.last().unwrap();
                blocks.push(plain);
                item = toks[j].2;
                k = j + 1;
                continue;
            }
        }
        if word(k, b"fn") && *blocks.last().unwrap() {
            // (its body: the first `{` or `;` past it at its depth)
            let mut j = k + 1;
            while j < toks.len() && !sym(j, b'{') && !sym(j, b';') {
                if toks[j].0 == 1 && matches!(s[toks[j].1], b'(' | b'[') {
                    j = close(j).unwrap_or(toks.len());
                }
                j += 1;
            }
            if sym(j, b'{') {
                let Some(end) = close(j) else { break };
                // (from the item's first token, as lexer::split's item starts: past the comments before it)
                let from = toks[toks.partition_point(|t| t.1 < item)].1;
                let sig = &body[from..toks[j].1];
                let at = t.1 - from;
                let concrete = !sig.contains('{')
                    && sig.find("fn ") == Some(at)
                    && sig.find('(').is_some_and(|b| b > at && !sig[at..b].contains('<'))
                    && !sig.contains("impl ")
                    && !sig.contains("const fn");
                if concrete {
                    out.push((toks[j].1, toks[end].2));
                }
                item = toks[end].2;
                k = end + 1;
                continue;
            }
            k = j;
            continue;
        }
        // (any other bracket: read as it is, with what is in it)
        if t.0 == 1 && matches!(s[t.1], b'(' | b'[' | b'{') {
            let Some(end) = close(k) else { break };
            k = end + 1;
            if s[t.1] == b'{' {
                item = toks[end].2;
            }
            continue;
        }
        k += 1;
    }
    let mut h = KeyHasher::new();
    let mut last = 0;
    for &(a, b) in &out {
        h.add(&body[last..a]);
        h.add(&(lexer::count_newlines(&s[a..b]) as u64));
        last = b;
    }
    h.add(&body[last..]);
    h.add(&(out.len() as u64));
    h.finish()
}

/// interface_hash as it was: the items of the text with its modules flattened, a fn that is not generic by its
/// signature only, any other item by its text (and a fn by its line)
#[cfg(test)]
fn interface_hash_flat(text: &str) -> Key {
    let mut h = KeyHasher::new();
    // (flatten the inside of `pub mod name {` and the last `}`)
    let body = match (text.find('{'), text.rfind('}')) {
        (Some(a), Some(b)) if a < b => &text[a + 1..b],
        _ => text,
    };
    let flat = lexer::flatten_modules(body);
    let inner: &str = flat.as_deref().unwrap_or(body);
    let items = match lexer::split(inner) {
        Ok(i) => i,
        Err(_) => {
            h.add(text);
            return h.finish();
        }
    };
    for it in &items {
        let t = &inner[it.start..it.end];
        let header_generic = match it.kind {
            ItemKind::ImplMember(hi) => items.get(hi as usize).is_some_and(|hd| inner[hd.start..hd.end].contains('<')),
            ItemKind::TraitMember(_) => true,
            _ => false,
        };
        let sig_end = t.find('{').unwrap_or(t.len());
        let sig = &t[..sig_end];
        let is_fn = sig.contains("fn ");
        let generic_fn = match (sig.find("fn "), sig.find('(')) {
            (Some(a), Some(b)) if a < b => sig[a..b].contains('<'),
            _ => true,
        };
        let concrete = is_fn && !header_generic && !generic_fn && !sig.contains("impl ") && !sig.contains("const fn") && sig_end < t.len();
        if concrete {
            h.add(&1u8);
            h.add(sig);
        } else {
            h.add(&2u8);
            h.add(t);
            if is_fn {
                h.add(&(it.line as u64));
            }
        }
    }
    h.finish()
}

/// A hex string (in place of u128::from_str_radix: zustc's std does not have it)
fn parse_hex(s: &str) -> Option<u128> {
    let mut v: u128 = 0;
    for c in s.bytes() {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => return None,
        };
        v = (v << 4) | d as u128;
    }
    Some(v)
}

/// Invalidate both fingerprints before replacing an object. If a build
/// stops here, the next edit must not save the new bytes under the old
/// key (or restore the old bytes under the new one).
fn replace_workspace_object(op: &std::path::Path, object: &[u8]) -> R<()> {
    for file in [op.with_extension("fp2"), op.with_extension("fp")] {
        if let Err(e) = std::fs::remove_file(&file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(format!("{}: {e}", file.display()));
        }
    }
    crate::fsw::replace(op.with_extension("obj-tmp"), op, object).map_err(|e| format!("{}: {e}", op.display()))
}

/// A binary can return to its previous dependency interface, or to
/// either of its two most recent sources after a short series of edits.
/// Keep the complete fingerprint with each object. The linker still
/// sees the current dependency objects, including body-only changes.
fn previous_binary_object(op: &std::path::Path, old: &str, fp: &str, edit: bool, optimized: bool) -> R<Option<bool>> {
    fn lookup<'a>(data: &'a [u8], fp: &str) -> Option<(&'a [u8], &'a [u8])> {
        let (payload, checksum) = data.split_at(data.len().checked_sub(16)?);
        let record = payload.strip_prefix(fp.as_bytes())?.strip_prefix(b"rev2")?;
        let (size, rest) = record.split_at_checked(4)?;
        let (extra, object) = rest.split_at_checked(u32::from_le_bytes(size.try_into().ok()?) as usize)?;
        (!object.is_empty() && checksum == crate::key::text_key(payload).to_le_bytes()).then_some((object, extra))
    }

    let path = op.with_extension("prev-obj");
    let older = op.with_extension("older-obj");
    let previous = std::fs::read(&path).ok();
    let mut hit = previous.as_deref().and_then(|data| lookup(data, fp));
    let second;
    if edit && hit.is_none() {
        second = std::fs::read(&older).ok();
        hit = second.as_deref().and_then(|data| lookup(data, fp));
    }
    let Ok(current) = std::fs::read(op) else { return Ok(None) };
    let changed = hit.is_some_and(|(obj, _)| obj != current.as_slice());
    // A failed compile leaves the same primary object in place.
    // Retrying it should not evict the other saved revision.
    if previous.as_deref().and_then(|data| lookup(data, old)).is_none() {
        if edit && previous.as_deref().is_some_and(|data| !data.starts_with(fp.as_bytes())) {
            let _ = std::fs::remove_file(&older);
            let _ = std::fs::rename(&path, &older);
        }
        // Keep the precise input key and format slots with the object.
        // An undo can then be followed by another data-only edit.
        let extra = if optimized { messages::saved_format(op, old) } else { None };
        let size = extra.as_ref().map_or(0, Vec::len);
        let mut record = Vec::with_capacity(old.len() + 24 + size + current.len());
        record.extend_from_slice(old.as_bytes());
        record.extend_from_slice(b"rev2");
        record.extend_from_slice(&(size as u32).to_le_bytes());
        if let Some(extra) = extra { record.extend_from_slice(&extra); }
        record.extend_from_slice(&current);
        record.extend_from_slice(&crate::key::text_key(&record).to_le_bytes());
        let _ = crate::fsw::replace(path.with_extension("prev-tmp"), &path, record);
    }
    let Some((object, extra)) = hit else { return Ok(None) };
    let primary = op.with_extension("fp");
    if changed {
        replace_workspace_object(op, object)?;
    }
    if optimized && let Some((precise, slots)) = extra.split_at_checked(32) {
        let _ = crate::fsw::write(op.with_extension("messages"), slots);
        let _ = crate::fsw::write(op.with_extension("fp2"), precise);
    }
    crate::fsw::write(&primary, fp).map_err(|e| format!("{}: {e}", primary.display()))?;
    Ok(Some(changed))
}

/// A crate's key in the store shared by projects: its fingerprint (`.fp`: the compiler, the settings, the text, the
/// dependencies' interfaces, nothing of the project), and the store's format
fn store_key(fp: &str) -> String {
    let mut h = KeyHasher::new();
    h.add("zust-store-1");
    h.add(fp);
    key_hex(h.finish())
}

impl Session {
    /// A text made from inputs, kept in out_dir/<name>.<what> by the inputs' hash (for what a build scans of the
    /// crates that did not change, at each build of those that use them). None when make has none (what it is made
    /// from has no text: nothing is kept). With ZUSTC_ITEMS_VERIFY, also made again, and a kept one that differs is an
    /// error
    fn kept_text(&self, out_dir: &std::path::Path, name: &str, what: &str, inputs: &[&str], make: impl Fn() -> Option<String>) -> Option<String> {
        let keys: Vec<Key> = if self.opts.no_cache { vec![] } else { inputs.iter().map(|x| crate::key::text_key(x.as_bytes())).collect() };
        self.kept_text_by(out_dir, name, what, &keys, make)
    }

    /// kept_text, by its inputs' keys (each input's text_key, or a key that tells it as well: OwnTexts::key)
    fn kept_text_by(&self, out_dir: &std::path::Path, name: &str, what: &str, keys: &[Key], make: impl Fn() -> Option<String>) -> Option<String> {
        if self.opts.no_cache {
            return make();
        }
        let mut h = KeyHasher::new();
        h.add(&self.cid);
        h.add(what);
        for k in keys {
            h.add(k);
        }
        let key = key_hex(h.finish());
        let p = out_dir.join(format!("{name}.{what}").as_str());
        let kept = std::fs::read_to_string(p.as_path()).ok().and_then(|mut old| {
            old.strip_prefix(key.as_str())?.strip_prefix('\n')?;
            Some(old.split_off(key.len() + 1))
        });
        match kept {
            Some(text) => {
                if std::env::var_os("ZUSTC_ITEMS_VERIFY").is_some() && make().as_ref() != Some(&text) {
                    panic!("internal: the kept {what} of `{name}` differ from its own");
                }
                Some(text)
            }
            None => {
                let text = make()?;
                let _ = crate::fsw::write(p.as_path(), format!("{key}\n{text}"));
                Some(text)
            }
        }
    }

    /// The function locations of an interface belong to the dependency. Reachability
    /// needs them before the dependent's build or check cache has been opened.
    /// Share one record per interface between that pass and ws_source.
    fn kept_fn_bodies(&mut self, out_dir: &std::path::Path, name: &str, t: &str, fp: Key) -> crate::stub::FnBodies {
        if self.opts.no_cache {
            return crate::stub::fn_bodies(t);
        }
        let key = {
            let mut h = KeyHasher::new();
            h.add(&self.cid);
            h.add("stub: fn bodies 3");
            h.add(&fp);
            h.finish()
        };
        let verify = |fns: &crate::stub::FnBodies| {
            if std::env::var_os("ZUSTC_DEP_PART_VERIFY").is_some() && *fns != crate::stub::fn_bodies(t) {
                panic!("internal: the kept fn bodies of a dependency differ from its text's");
            }
        };
        if let Some(fns) = self.mem.get(&key).and_then(|b| crate::stub::fn_bodies_of(b)) {
            verify(&fns);
            return fns;
        }
        let path = out_dir.join(format!("{name}.fn-index").as_str());
        if let Ok(mut data) = std::fs::read(path.as_path())
            && let Some(n) = data.len().checked_sub(32)
            && data[n..n + 16] == key.to_le_bytes()
            && crate::key::text_key(&data[..n + 16]).to_le_bytes() == data[n + 16..]
            && let Some(fns) = crate::stub::fn_bodies_of(&data[..n])
        {
            verify(&fns);
            data.truncate(n);
            self.mem.insert(key, data);
            return fns;
        }
        let fns = crate::stub::fn_bodies(t);
        let mut data = crate::stub::fn_bodies_bytes(&fns);
        let len = data.len();
        data.extend_from_slice(&key.to_le_bytes());
        let checksum = crate::key::text_key(&data);
        data.extend_from_slice(&checksum.to_le_bytes());
        let _ = crate::fsw::write(path.as_path(), &data);
        data.truncate(len);
        self.mem.insert(key, data);
        fns
    }

    /// For each dependency (by its place in deps) and each of its stub items: whether the item has fns with bodies and
    /// the record leaves out all of those bodies, as ws_source leaves them out (reach_by_name then reads only the item's
    /// words outside them). A fn's place is the one it has in the whole text, as in the pruned text ws_source drops
    /// bodies in (stub::fns_after_prune). None where the record leaves out no body of any
    fn sig_only_items(&mut self, out_dir: &std::path::Path, crates: &[CrateSpec], deps: &[usize], texts: &[Option<(String, crate::srcmap::SrcMap)>],
        dep_items: &[Option<Vec<crate::stub::StubItem>>], record: &bodies::BodyRecord) -> Option<Vec<Vec<bool>>> {
        let mut any = false;
        let mut out = Vec::with_capacity(deps.len());
        for &j in deps {
            let items = dep_items[j].as_ref().map_or(&[][..], Vec::as_slice);
            let mut v = vec![false; items.len()];
            let t = &texts[j].as_ref().unwrap().0;
            let fp = bodies::text_fp(t);
            if let Some(set) = record.places(&crates[j].name, fp) {
                let fns = self.kept_fn_bodies(out_dir, &crates[j].name, t, fp);
                for (k, it) in items.iter().enumerate() {
                    let from = fns.partition_point(|f| f.at < it.start);
                    let inside = fns[from..].iter().take_while(|f| f.at < it.end).filter_map(|f| f.body.map(|b| (f.line, f.ord, b)));
                    let mut n = 0;
                    let mut all = true;
                    for (line, o, (_, z, may)) in inside {
                        if z > it.end {
                            break;
                        }
                        n += 1;
                        all &= may && set.contains(&bodies::place(line, o));
                    }
                    v[k] = n > 0 && all;
                }
                any |= v.iter().any(|&x| x);
            }
            out.push(v);
        }
        any.then_some(out)
    }

    /// The key a dependency's interface text keeps its stub items by (dep_stub_items), and its reach by (Reach)
    fn stub_items_key(&self, text: &str) -> String {
        stub_items_key(self.cid, text)
    }
}

/// The key of a dependency interface's items (dep_stub_items): of its text
fn stub_items_key(cid: Key, text: &str) -> String {
    let mut h = KeyHasher::new();
    h.add(&cid);
    h.add("stub items 6");
    h.add(&crate::key::text_key(text.as_bytes()));
    key_hex(h.finish())
}

/// stub::items of a dependency crate's interface, kept in out_dir/<name>.items by the text's hash: the interface
/// of a crate that did not change is the same at each build of the crates that use it. With
/// ZUSTC_ITEMS_VERIFY, also made again, and a kept one that differs is an error
/// (with full false: a kept one with only its items' ranges, `use` flags and hashes (stub::decode_item_ranges),
/// what pruning by a kept reach reads (Reach); the bool says whether the items are whole)
fn dep_stub_items(no_cache: bool, out_dir: &std::path::Path, name: &str, text: &str, key: &str, full: bool) -> (Vec<crate::stub::StubItem>, bool) {
    if no_cache {
        return (crate::stub::items(text), true);
    }
    let p = out_dir.join(format!("{name}.items").as_str());
    let kept = std::fs::read_to_string(p.as_path()).ok().and_then(|old| {
        let rest = old.strip_prefix(key)?.strip_prefix('\n')?;
        if full { crate::stub::decode_items(rest) } else { crate::stub::decode_item_ranges(rest) }
    });
    match kept {
        Some(items) => {
            if full && std::env::var_os("ZUSTC_ITEMS_VERIFY").is_some() && crate::stub::items(text) != items {
                panic!("internal: the kept items of `{name}`'s interface differ from its interface's");
            }
            (items, full)
        }
        None => {
            let items = crate::stub::items(text);
            if let Some(enc) = crate::stub::encode_items(&items) {
                let _ = crate::fsw::write(p.as_path(), format!("{key}\n{enc}"));
            }
            (items, true)
        }
    }
}

/// (path, name) pairs as lines, `a b c\tname` (decode_paths); None if a path's segment or a name is not one word
fn encode_paths(pairs: &[(Vec<String>, String)]) -> Option<String> {
    let word = |w: &str| !w.is_empty() && !w.bytes().any(|c| c.is_ascii_whitespace());
    let mut out = String::new();
    for (path, name) in pairs {
        if !path.iter().all(|w| word(w)) || !word(name) {
            return None;
        }
        out.push_str(&path.join(" "));
        out.push('\t');
        out.push_str(name);
        out.push('\n');
    }
    Some(out)
}

/// (root, name, alias) triples as lines, `root\tname\talias` (decode_triples); None if one has a tab or a line break
fn encode_triples(triples: &[(String, String, String)]) -> Option<String> {
    let mut out = String::new();
    for (a, b, c) in triples {
        if [a, b, c].iter().any(|w| w.contains(['\t', '\n', '\r'])) {
            return None;
        }
        out.push_str(a);
        out.push('\t');
        out.push_str(b);
        out.push('\t');
        out.push_str(c);
        out.push('\n');
    }
    Some(out)
}

fn decode_triples(text: &str) -> Vec<(String, String, String)> {
    text.split('\n').filter(|l| !l.is_empty()).filter_map(|l| {
        let mut w = l.splitn(3, '\t');
        Some((w.next()?.to_string(), w.next()?.to_string(), w.next()?.to_string()))
    }).collect()
}

fn decode_paths(text: &str) -> Vec<(Vec<String>, String)> {
    text.lines().filter_map(|l| {
        let (path, name) = l.split_once('\t')?;
        Some((path.split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect(), name.to_string()))
    }).collect()
}

fn builtin_name(m: crate::macros::ReexportedBuiltinMacro) -> &'static str {
    use crate::macros::ReexportedBuiltinMacro as B;
    match m {
        B::File => "file",
        B::Line => "line",
        B::ModulePath => "module_path",
        B::Concat => "concat",
        B::Stringify => "stringify",
    }
}

fn builtin_of(name: &str) -> Option<crate::macros::ReexportedBuiltinMacro> {
    use crate::macros::ReexportedBuiltinMacro as B;
    Some(match name {
        "file" => B::File,
        "line" => B::Line,
        "module_path" => B::ModulePath,
        "concat" => B::Concat,
        "stringify" => B::Stringify,
        _ => return None,
    })
}

/// The independent library build holds some of the host graph's job
/// budget until it exits. Reap it before returning the slots, even if it
/// failed. The final target build validates its outputs separately.
struct WorkspaceSeed {
    pid: i32,
    jobs: usize,
}

impl WorkspaceSeed {
    fn released(&mut self) -> usize {
        if self.pid > 0 {
            let mut status = 0;
            // SAFETY: wait only for the seed child. WNOHANG never blocks.
            if unsafe { c_waitpid(self.pid, &mut status, 1) } != self.pid {
                return 0;
            }
            self.pid = 0;
        }
        self.jobs
    }
}

impl Drop for WorkspaceSeed {
    fn drop(&mut self) {
        if self.pid > 0 { wait_child(self.pid); }
    }
}

#[cfg(unix)]
#[test]
fn library_seed_releases_its_jobs_only_after_exit() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    // This seed cannot exit before the parent closes its pipe. A failed
    // speculative build also gives its full allocation back to the host.
    let mut child = Command::new("sh").args(["-c", "read line; exit 1"])
        .stdin(Stdio::piped()).spawn().unwrap();
    let mut seed = WorkspaceSeed { pid: child.id() as i32, jobs: 3 };
    let busy = seed.released();
    drop(child.stdin.take());
    assert_eq!(busy, 0);
    let start = Instant::now();
    while seed.released() == 0 {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(seed.pid, 0);
    assert_eq!(seed.released(), 3);
}

/// Start large host crates while the independent target libraries are
/// still building. Worker wrappers often have little source of their
/// own but use thousands of dependency items. Give each item the weight
/// of a short signature in the estimate. Ties retain dependency order.
fn host_build_order(n: usize, work: impl Fn(usize) -> (usize, usize)) -> Vec<usize> {
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by_key(|&k| {
        let (bytes, items) = work(k);
        std::cmp::Reverse(bytes.saturating_add(items.saturating_mul(96)))
    });
    order
}

#[test]
fn host_build_order_prioritizes_large_inputs_and_preserves_ties() {
    let jobs = [(900, 0), (300, 2), (900, 0), (10, 100), (2000, 0)];
    let order = host_build_order(jobs.len(), |k| jobs[k]);
    assert_eq!(order, [3, 4, 0, 2, 1]);
}

#[derive(Clone, Copy)]
enum WorkspaceJob {
    Interface(usize), // index in crates
    Compile(usize),   // index in stale
}

/// Read whichever worker has output first. Workers can fill the pipe
/// before exiting, so waiting for a PID alone can deadlock.
#[cfg(target_os = "linux")]
fn ready_worker<T>(kids: &[(T, i32, i32)]) -> usize {
    #[repr(C)]
    struct PollFd { fd: i32, events: i16, revents: i16 }
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, count: usize, timeout: i32) -> i32;
    }
    let mut fds: Vec<_> = kids.iter().map(|&(_, _, fd)| PollFd { fd, events: 1, revents: 0 }).collect();
    // SAFETY: the array contains one Linux pollfd per open read end.
    // On failure fall back to a blocking read of the first worker.
    if unsafe { poll(fds.as_mut_ptr(), fds.len(), -1) } > 0 {
        return fds.iter().position(|fd| fd.revents != 0).unwrap_or(0);
    }
    0
}

#[cfg(not(target_os = "linux"))]
fn ready_worker<T>(_: &[(T, i32, i32)]) -> usize { 0 }

/// Packed diagnostics are also the payload of a check worker's pipe.
/// A short or malformed result is a miss, never a successful check.
fn pack_diagnostics(out: &mut Vec<u8>, errors: &[String]) {
    crate::build_cache::put_uv(out, errors.len() as u64);
    for error in errors {
        crate::build_cache::put_uv(out, error.len() as u64);
        out.extend_from_slice(error.as_bytes());
    }
}

fn unpack_diagnostics(data: &[u8]) -> Option<Vec<String>> {
    let mut r = crate::build_cache::Rd { d: data, pos: 0 };
    let n = usize::try_from(r.uv()?).ok()?;
    if n > data.len() { return None; }
    let mut errors = Vec::new();
    for _ in 0..n {
        let len = usize::try_from(r.uv()?).ok()?;
        if len > data.len() - r.pos { return None; }
        errors.push(std::str::from_utf8(r.take(len)?).ok()?.to_owned());
    }
    (r.pos == data.len()).then_some(errors)
}

/// A passing .chk is just the fingerprint. A failed check also depends on
/// the source positions referenced by its already relocated diagnostics.
fn failed_check_key(fp: &str, root: &str, deps: &[usize], texts: &[Key]) -> Key {
    let mut h = KeyHasher::new();
    h.add(&fp);
    h.add(&root);
    for &j in deps { h.add(&texts[j]); }
    h.finish()
}

fn failed_check(data: &[u8], key: Key) -> Option<Vec<String>> {
    let rest = data.strip_prefix(b"err1:")?.strip_prefix(&key.to_le_bytes())?;
    let (sum, payload) = rest.split_at_checked(16)?;
    if sum != object_hash(payload).to_le_bytes() { return None; }
    unpack_diagnostics(payload).filter(|errors| !errors.is_empty())
}

fn write_failed_check(path: &std::path::Path, key: Key, errors: &[String]) {
    let mut data = b"err1:".to_vec();
    data.extend_from_slice(&key.to_le_bytes());
    let at = data.len();
    data.extend_from_slice(&[0; 16]);
    pack_diagnostics(&mut data, errors);
    let sum = object_hash(&data[at + 16..]);
    data[at..at + 16].copy_from_slice(&sum.to_le_bytes());
    let tmp = path.with_extension(format!("chk-{}.tmp", std::process::id()));
    let _ = crate::fsw::replace(tmp, path, data);
}

fn key_hex(k: Key) -> String {
    let mut buf = Vec::with_capacity(32);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for b in k.to_be_bytes() {
        buf.push(HEX[(b >> 4) as usize]);
        buf.push(HEX[(b & 15) as usize]);
    }
    String::from_utf8(buf).unwrap()
}

/// The words a crate's reach (reach_by_name) is found from: each of own's identifiers with how it is read (bits: 1 as a
/// member, crate::stub::member_position; 2 as a path; 4 as a possible inherent member use, including after a dot), and whether own imports a dependency's
/// names with a glob. A kept reach (<name>.reach) is found from the words of the builds since its dependencies'
/// interfaces last changed, put together, so that it only grows: an edit and its revert, whose words differ, get the
/// same dependencies' part of the source, which the preparation predicted from the last build's (prep_spec) needs
#[derive(Clone, Default, PartialEq, Debug)]
struct ReachWords {
    words: FxMap<String, u8>,
    glob: bool,
}

#[cfg(test)]
#[test]
fn reach_word_additions_require_absence_and_unchanged_glob() {
    let mut known = ReachWords::default();
    known.words.insert("run".to_string(), 1);
    let mut now = known.clone();
    now.words.insert("label".to_string(), 2);
    let absent = |word: &str, _: u8| !"pub fn run() {}".contains(word);
    assert!(known.additions_are_local(&now, absent));
    now.glob = true;
    assert!(!known.additions_are_local(&now, absent));
    now.glob = false;
    now.words.insert("run".to_string(), 3);
    assert!(!known.additions_are_local(&now, absent));
    now.words.remove("run");
    now.words.insert("new_method".to_string(), 4);
    assert!(!known.additions_are_local(&now, |w, _| !"fn new_method() {}".contains(w)));
}

impl ReachWords {
    /// own's words (c's own text, its dependencies deps)
    fn of(c: &CrateSpec, own: &str, deps: &[usize], crates: &[CrateSpec]) -> ReachWords {
        let b = own.as_bytes();
        let own_toks = lexer::tokenize_shared(b);
        let mut words: FxMap<String, u8> = FxMap::default();
        for (q, t) in own_toks.iter().enumerate() {
            // (not a lifetime's name)
            if t.0 == 0 && !(t.1 > 0 && b[t.1 - 1] == b'\'') && let Ok(w) = std::str::from_utf8(&b[t.1..t.2]) {
                // In `std::hint::black_box`, `hint` can name a module or type, but cannot call
                // an inherent method. Keep the call bit for `Type::hint::<T>` and `x.hint()`.
                let m = if crate::stub::member_position(b, &own_toks, q) {
                    if crate::stub::after_dot(b, &own_toks, q) { 1 | 4 } else { 1 }
                } else if q >= 2 && q + 3 < own_toks.len() && own_toks[q + 3].0 == 0
                    && [q - 2, q - 1, q + 1, q + 2].iter().all(|&i| b[own_toks[i].1] == b':')
                {
                    2
                } else {
                    2 | 4
                };
                match words.get_mut(w) {
                    Some(x) => *x |= m,
                    None => {
                        words.insert(w.to_string(), m);
                    }
                }
            }
        }
        // (`use dep::..::*;`, of a dependency's name or one c gives it)
        let dep_names: FxSet<&str> = deps.iter().map(|&j| crates[j].name.as_str()).chain(c.aliases.iter().map(|(a, _)| a.as_str())).collect();
        let glob = own_toks.iter().enumerate().any(|(x, t)| {
            t.0 == 0 && &b[t.1..t.2] == b"use" && {
                let mut y = x + 1;
                while own_toks.get(y).is_some_and(|t| t.0 != 0 && b[t.1] == b':') {
                    y += 1;
                }
                let first = own_toks.get(y).map_or(&b""[..], |t| &b[t.1..t.2]);
                dep_names.contains(std::str::from_utf8(first).unwrap_or(""))
                    && own_toks[y..].iter().take_while(|t| b[t.1] != b';').any(|t| b[t.1] == b'*')
            }
        });
        ReachWords { words, glob }
    }

    /// Whether a reach found from these words reaches all that one from other's would (reach_by_name reads more
    /// from more words)
    fn covers(&self, other: &ReachWords) -> bool {
        (self.glob || !other.glob) && other.words.iter().all(|(w, &m)| self.words.get(w).is_some_and(|&x| x & m == m))
    }

    /// The extra words of a small edit cannot activate an item or trait
    /// if none can affect the dependency closure. All identifier keys
    /// in stub::items come from those texts (a synthetic glob key starts
    /// with '*'). A substring hit is inconclusive, so recompute as usual.
    fn additions_are_local(&self, other: &ReachWords, mut absent: impl FnMut(&str, u8) -> bool) -> bool {
        if other.glob && !self.glob { return false; }
        let mut probes = 0;
        for (word, &mask) in &other.words {
            if self.words.get(word).is_some_and(|&old| old & mask == mask) { continue; }
            probes += 1;
            if probes > 8 || word == "impl" || !absent(word, mask) { return false; }
        }
        true
    }

    fn extend(&mut self, other: &ReachWords) {
        self.glob |= other.glob;
        for (w, &m) in &other.words {
            *self.words.entry(w.clone()).or_default() |= m;
        }
    }

    /// The number of these words other does not have
    fn beyond(&self, other: &ReachWords) -> usize {
        self.words.keys().filter(|w| !other.words.contains_key(w.as_str())).count()
    }

    /// The words in a fixed order
    fn sorted(&self) -> Vec<(&str, u8)> {
        let mut v: Vec<(&str, u8)> = self.words.iter().map(|(w, &m)| (w.as_str(), m)).collect();
        v.sort_unstable();
        v
    }

    /// As one line (decode reads it back): `g1` or `g0`, then each word and its bits, `word:2`
    fn encode(&self) -> String {
        let mut out = String::from(if self.glob { "g1" } else { "g0" });
        for (w, m) in self.sorted() {
            out.push(' ');
            out.push_str(w);
            out.push(':');
            out.push((b'0' + m) as char);
        }
        out
    }

    fn decode(line: &str) -> Option<ReachWords> {
        let mut f = line.split(' ');
        let glob = match f.next()? { "g1" => true, "g0" => false, _ => return None };
        let mut words: FxMap<String, u8> = FxMap::default();
        for x in f {
            let (w, m) = x.rsplit_once(':')?;
            let m: u8 = m.parse().ok().filter(|&m| (1..=7).contains(&m))?;
            words.insert(w.to_string(), m);
        }
        Some(ReachWords { words, glob })
    }
}

/// The items of the dependencies' interfaces (dep_items, of the crates deps) reachable by name from the identifiers of
/// own (words, ReachWords), by (crate, item), in order (precise_fp's reach). Each identifier is read where it is written: a name in crate
/// c names an item of c or of a crate c depends on (`Match` in memchr is not regex-automata's), and an impl of a trait
/// for a type of a crate is reached by the type's names once the trait is too (StubItem::gate), not by every crate
/// that writes `Serialize`, nor by an item that writes `T` or `fmt`. ZUSTC_REACH_OR: by every name, as before
/// (sig_only[p][k]: item k of the dependency at place p of deps has fns whose bodies are all left out (session/bodies.rs):
/// its words in those bodies name nothing, StubItem::sig_idents)
/// (trait_fns: a trait's provided fns (StubItem::parent, of a trait) reached by their names, read anywhere once the
/// trait is: a check's. Else with the trait, as a build compiles them: a trait object's vtable has a slot for each, in
/// the crates that make one and those that call through it)
fn reach_by_name(c: &CrateSpec, words: &ReachWords, deps: &[usize], crates: &[CrateSpec], dep_items: &[Option<Vec<crate::stub::StubItem>>], sig_only: Option<&[Vec<bool>]>, trait_fns: bool, watch: Option<&mut String>) -> Vec<(usize, usize)> {
    if std::env::var_os("ZUSTC_REACH_OR").is_some() || deps.len() >= 127 {
        return reach_by_any_name(c, words, deps, dep_items);
    }
    let n = deps.len();
    let own_bit: u128 = 1 << n;
    let items = |p: usize| dep_items[deps[p]].as_ref().unwrap();
    // (can_name[p]: the crates whose words may name crate p's items, as bits of their places in deps (own's: own_bit):
    //  p, the crates that depend on it, and those that depend on one that re-exports it (`pub use serde_core::de;`
    //  in serde: own's `de::Unexpected` is serde_core's), by their places in deps)
    let by_crate_name: FxMap<&str, usize> = crates.iter().enumerate().map(|(x, c)| (c.name.as_str(), x)).collect();
    let mut place = vec![usize::MAX; crates.len()];
    for (p, &j) in deps.iter().enumerate() {
        place[j] = p;
    }
    let named = |spec: &CrateSpec, seg: &str| -> Option<usize> {
        let name = spec.aliases.iter().find(|(a, _)| a == seg).map_or(seg, |(_, n)| n.as_str());
        spec.deps.iter().any(|d| d == name).then(|| by_crate_name.get(name).map(|&x| place[x]).filter(|&p| p != usize::MAX)).flatten()
    };
    let direct = |spec: &CrateSpec| -> Vec<usize> {
        spec.deps.iter().filter_map(|d| by_crate_name.get(d.as_str()).map(|&x| place[x]).filter(|&p| p != usize::MAX)).collect()
    };
    let reexported: Vec<Vec<usize>> = (0..n).map(|p| {
        let spec = &crates[deps[p]];
        // (a `pub use`, `#[doc(inline)] pub use serde_core::de;`: its path's first segment, the names it lists first)
        let mut v: Vec<usize> = items(p).iter().filter(|it| it.is_pub && !it.is_impl && it.keys.is_some())
            .filter_map(|it| named(spec, it.names.first()?)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }).collect();
    let scope = |start: Vec<usize>| -> Vec<bool> {
        let mut seen = vec![false; n];
        let mut st = start;
        while let Some(p) = st.pop() {
            if !std::mem::replace(&mut seen[p], true) {
                st.extend(reexported[p].iter().copied());
            }
        }
        seen
    };
    let mut can_name = vec![0u128; n];
    for p in 0..n {
        let mut start = direct(&crates[deps[p]]);
        start.push(p);
        for (t, ok) in scope(start).into_iter().enumerate() {
            if ok {
                can_name[t] |= 1 << p;
            }
        }
    }
    for (t, ok) in scope(direct(c)).into_iter().enumerate() {
        if ok {
            can_name[t] |= own_bit;
        }
    }
    // Inherent methods can be called on a value returned through
    // several layers of dependencies, even when its defining crate
    // is not directly in scope. Include all such callers, but avoid
    // pulling methods in for a word from an unrelated crate.
    let mut can_call = can_name.clone();
    for via in 0..n {
        let callers = can_call[via];
        for mask in &mut can_call {
            if *mask & (1 << via) != 0 {
                *mask |= callers;
            }
        }
    }
    // (a member's name, `x.nn()`, names its trait only where the trait is in scope: in a crate that can name the
    //  trait's, and in own where own imports it (then own writes its name) or a dependency's names with a glob)
    let own_glob = words.glob;
    // (in a dependency: where it defines the trait, imports it by name, or imports by a glob from a crate it can name)
    let imports: Vec<FxSet<&str>> = (0..n).map(|p| items(p).iter().filter(|it| it.is_use)
        .flat_map(|it| it.keys.iter().flatten().map(String::as_str)).collect()).collect();
    // (the crates a crate's globs import from, with those they re-export: `use num_traits::*;`, not `use super::*;`)
    let globbed: Vec<Vec<bool>> = (0..n).map(|c| {
        let spec = &crates[deps[c]];
        scope(imports[c].iter().filter_map(|w| named(spec, w.strip_prefix('*')?)).collect())
    }).collect();
    let member_scope = |name: &str, t: usize| -> u128 {
        let mut m = if own_glob { own_bit & can_name[t] } else { 0 };
        for c in 0..n {
            if c == t || can_name[t] & (1 << c) != 0 && (imports[c].contains(name) || globbed[c][t]) {
                m |= 1 << c;
            }
        }
        m
    };
    // (the names each crate defines (no use's or impl's): an impl's target named by one of its crate's is its crate's
    //  type, which only the crates that can name it write)
    let defined: Vec<FxSet<&str>> = (0..n).map(|p| items(p).iter()
        .filter(|it| !it.is_impl && !it.is_use && it.keys.is_none() && it.parent.is_none())
        .flat_map(|it| it.names.iter().map(String::as_str)).collect()).collect();
    let defined_any: FxSet<&str> = defined.iter().flatten().copied().collect();
    // (a type alias's targets among the crates' types, `pub type AnsiString<'a> = AnsiGenericString<'a, str>;`: an impl
    //  for the alias is one for them, reached by their names too, as a value of the type names no alias.
    //  Only use aliases from the impl crate's dependency graph. An unrelated
    //  crate may have an entirely different type with the same name.)
    let mut alias_targets: FxMap<&str, Vec<(&str, u128)>> = FxMap::default();
    for (owner, it) in (0..n).flat_map(|p| items(p).iter().map(move |it| (p, it))) {
        let [name] = it.names.as_slice() else { continue };
        if it.is_impl || it.is_use || it.keys.is_some() || it.parent.is_some()
            || it.idents.iter().position(|w| w == name).is_none_or(|q| q == 0 || it.idents[q - 1] != "type")
        {
            continue;
        }
        let targets = it.idents.iter().map(String::as_str).filter(|w| *w != name && defined_any.contains(w));
        alias_targets.entry(name.as_str()).or_default().extend(targets.map(|t| (t, can_call[owner])));
    }
    // (an item by its keys: scoped ones are reached by a word of a crate that can name the item's, the others by
    //  any; gated ones are impls that wait for their trait)
    #[derive(Clone, Copy)]
    enum Via { Scoped, Own, Gated(bool) }
    let mut by_name: FxMap<&str, Vec<(usize, usize, Via)>> = FxMap::default();
    // (the dependencies' traits by name: their crate, members' names and where a member's name is in its scope)
    let mut traits: FxMap<&str, Vec<(usize, &[String], u128)>> = FxMap::default();
    let open: FxSet<&str> = (0..n).flat_map(|p| items(p).iter()).filter_map(|it| it.open_trait.as_deref()).collect();
    // A bound on a marker trait can infer an otherwise unnamed type
    // from its impl, e.g. Option<Private> from a call taking None. There
    // are no method names to reach that impl through.
    let markers: FxSet<_> = (0..n).flat_map(|p| items(p).iter().filter_map(move |it| {
        if it.trait_members.as_deref() == Some(&[]) {
            Some((p, it.names.first()?.as_str()))
        } else {
            None
        }
    })).collect();
    let mut by_member: FxMap<&str, Vec<(usize, usize, u128)>> = FxMap::default();
    // (an inherent impl's members (StubItem::parent) by their names, read anywhere: `x.len()` names its fn)
    let mut by_method: FxMap<&str, Vec<(usize, usize)>> = FxMap::default();
    // (a trait's provided fns by their names, with trait_fns: read anywhere, an impl's `fn` that overrides one too)
    let mut by_trait_fn: FxMap<&str, Vec<(usize, usize)>> = FxMap::default();
    let of_trait = |p: usize, k: usize| items(p)[k].parent.is_some_and(|i| !items(p)[i].is_impl);
    for p in 0..n {
        for (k, it) in items(p).iter().enumerate() {
            if it.parent.is_some() {
                if let Some(name) = it.names.first() {
                    if !of_trait(p, k) {
                        by_method.entry(name.as_str()).or_default().push((p, k));
                    } else if trait_fns {
                        by_trait_fn.entry(name.as_str()).or_default().push((p, k));
                    }
                }
                continue;
            }
            let keys = it.keys.as_ref().unwrap_or(&it.names);
            // (an item no other crate can name: by its own crate's words)
            let via = if it.is_pub || it.is_impl { Via::Scoped } else { Via::Own };
            match &it.gate {
                // A type alias with no named dependency target (unit,
                // Box<()>, primitives) need never appear at the call site.
                // Reach its impl through the trait just as for the target.
                Some(gate) if keys.iter().any(|w| defined_any.contains(w.as_str())
                    && !alias_targets.get(w.as_str()).is_some_and(Vec::is_empty)) => {
                    if markers.contains(&(p, gate.as_str())) {
                        by_name.entry(gate.as_str()).or_default().push((p, k, Via::Scoped));
                    }
                    for w in keys {
                        by_name.entry(w.as_str()).or_default().push((p, k, Via::Gated(defined[p].contains(w.as_str()))));
                        for &(t, scope) in alias_targets.get(w.as_str()).map_or(&[][..], Vec::as_slice) {
                            if scope & (1 << p) == 0 { continue; }
                            by_name.entry(t).or_default().push((p, k, Via::Gated(defined[p].contains(t))));
                        }
                    }
                }
                // (an impl for a type of no dependency, `impl Value for fmt::Arguments<'_>` (`format_args!` makes one
                //  without naming it): by its trait's name, as one for no crate's type)
                Some(gate) => {
                    by_name.entry(gate.as_str()).or_default().push((p, k, Via::Scoped));
                    // (and by the crates' types among its trait's arguments, gated by the trait: `.into()` of a
                    //  PercentDecode reaches `impl<'a> From<PercentDecode<'a>> for Cow<'a, [u8]>`)
                    for w in it.names.iter().filter(|w| *w != gate && defined_any.contains(w.as_str())) {
                        by_name.entry(w.as_str()).or_default().push((p, k, Via::Gated(defined[p].contains(w.as_str()))));
                    }
                }
                None => {
                    for w in keys {
                        by_name.entry(w.as_str()).or_default().push((p, k, via));
                    }
                }
            }
            if let (Some(m), Some(name)) = (&it.trait_members, it.names.first()) {
                let scope = member_scope(name, p);
                traits.entry(name.as_str()).or_default().push((p, m.as_slice(), scope));
                // (a trait with an impl for a type of no crate, `impl Nb for u8` / `impl<T> Ext for T`, is also found
                //  by its members' names: a kept body's `5u8.nn()` names neither the trait nor a type that would
                //  lead to the impl, nor hashbrown's `T::IS_ZERO_SIZED` `impl<T> SizedTypeProperties for T`)
                if open.contains(name.as_str()) {
                    for w in m {
                        by_member.entry(w.as_str()).or_default().push((p, k, scope));
                    }
                }
            }
        }
    }
    // (a trait std has, implemented without being named: `{:?}`, `==`, `for x in`, `?`, `.await`. An impl of one is
    //  reached by its type's names alone, as one of a trait of no dependency)
    const STD_TRAITS: &[&str] = &[
        "Debug", "Display", "Clone", "Copy", "Drop", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Hasher", "BuildHasher", "Default",
        "Iterator", "IntoIterator", "DoubleEndedIterator", "ExactSizeIterator", "FusedIterator", "Extend", "FromIterator", "Sum", "Product",
        "Deref", "DerefMut", "Index", "IndexMut", "Add", "Sub", "Mul", "Div", "Rem", "Neg", "Not", "BitAnd", "BitOr", "BitXor", "Shl", "Shr",
        "AddAssign", "SubAssign", "MulAssign", "DivAssign", "RemAssign", "BitAndAssign", "BitOrAssign", "BitXorAssign", "ShlAssign", "ShrAssign",
        "From", "Into", "TryFrom", "TryInto", "AsRef", "AsMut", "Borrow", "BorrowMut", "ToOwned", "ToString", "FromStr", "Error",
        "Future", "IntoFuture", "Fn", "FnMut", "FnOnce", "Send", "Sync", "Unpin", "Sized", "Any", "Read", "Write", "BufRead", "Seek",
        "RangeBounds", "Termination", "UnwindSafe", "RefUnwindSafe", "Pointer", "LowerHex", "UpperHex", "Octal", "Binary", "LowerExp", "UpperExp",
        "Step", "SliceIndex", "Pattern", "Wake", "Allocator", "GlobalAlloc", "Tuple", "Freeze", "StructuralPartialEq", "Coroutine",
    ];
    // (a keyword names no item)
    const KEYWORDS: &[&str] = &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in",
        "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
        "unsafe", "use", "where", "while",
    ];
    // (an attribute's name, `#[inline]`, names no item either, but as a path or after a dot it is a fn's or a
    //  method's: zerocopy's `must_use(u)`, smallvec's `self.data.inline()`)
    const ATTRIBUTES: &[&str] = &["derive", "doc", "inline", "cfg", "allow", "repr", "must_use"];
    // (the crates each word was read in, as bits)
    let mut read_in: FxMap<&str, u128> = FxMap::default();
    let trait_ok = |gate: &str, read_in: &FxMap<&str, u128>, read_as_path: &FxMap<&str, u128>| STD_TRAITS.contains(&gate)
        || traits.get(gate).is_none_or(|defs| defs.iter().any(|&(t, members, scope)| {
            read_as_path.get(gate).is_some_and(|&m| m & can_name[t] != 0)
                || members.iter().any(|w| read_in.get(w.as_str()).is_some_and(|&m| m & scope != 0))
        }));
    // (and as a path: a word read only as a member names no item but a trait's member, crate::stub::member_position)
    let mut read_as_path: FxMap<&str, u128> = FxMap::default();
    // (and as a path or after a dot: what names an inherent impl's member, `T::new` / `x.len()`, not its definition
    //  `fn len(` nor a field's `len: usize`)
    let mut read_call: FxMap<&str, u128> = FxMap::default();

    let mut work: Vec<(&str, usize, bool)> = vec![];
    for (w, m) in words.sorted() {
        if m & 4 != 0 {
            *read_call.entry(w).or_default() |= own_bit;
        }
        for path in [false, true] {
            if m & if path { 2 } else { 1 } != 0 {
                let bits = if path { read_as_path.entry(w).or_default() } else { read_in.entry(w).or_default() };
                *bits |= own_bit;
                work.push((w, n, path));
            }
        }
    }
    for (&w, &bits) in &read_as_path {
        *read_in.entry(w).or_default() |= bits;
    }
    let why = std::env::var("ZUSTC_DEBUG_REACH_WHY").ok();
    let mut word_via: FxMap<(&str, usize), (usize, usize)> = FxMap::default();
    let mut item_via: FxMap<(usize, usize), (&str, usize)> = FxMap::default();
    let mut reached: Vec<(usize, usize)> = vec![];
    let mut seen_item: FxSet<(usize, usize)> = FxSet::default();
    // (gated impls whose trait is not reached yet, by the names that would reach it)
    let mut pending: FxMap<&str, Vec<(usize, usize)>> = FxMap::default();
    let mut is_pending: FxSet<(usize, usize)> = FxSet::default();
    let mut hit: Vec<(usize, usize)> = vec![];
    let mut waiting: Vec<(usize, usize)> = vec![];
    // (a use is reached by each of its keys apart: by one, it reads that key's path only (StubItem::key_paths), so
    //  that `use crate::cast::{AsPrimitive, FromPrimitive};` reached by `FromPrimitive` does not read `AsPrimitive`)
    let mut leaf_hit: Vec<(usize, usize)> = vec![];
    let mut seen_leaf: FxSet<(usize, usize, &str)> = FxSet::default();
    let by_leaf = |p: usize, k: usize| items(p)[k].is_use && !items(p)[k].key_paths.is_empty();
    while let Some((w, from, path)) = work.pop() {
        let bit: u128 = 1 << from;
        hit.clear();
        leaf_hit.clear();
        for &(p, k, via) in by_name.get(w).filter(|_| path).map_or(&[][..], Vec::as_slice) {
            let leaf = by_leaf(p, k);
            if if leaf { seen_leaf.contains(&(p, k, w)) } else { seen_item.contains(&(p, k)) } {
                continue;
            }
            match via {
                Via::Scoped if can_name[p] & bit == 0 => {}
                Via::Own if from != p => {}
                Via::Scoped | Via::Own if leaf => leaf_hit.push((p, k)),
                Via::Scoped | Via::Own => hit.push((p, k)),
                Via::Gated(local) if local && can_name[p] & bit == 0 => {}
                Via::Gated(_) => {
                    let gate = items(p)[k].gate.as_deref().unwrap();
                    if trait_ok(gate, &read_in, &read_as_path) {
                        hit.push((p, k));
                    } else if is_pending.insert((p, k)) {
                        for &(_, members, _) in traits.get(gate).map_or(&[][..], Vec::as_slice) {
                            for m in members {
                                pending.entry(m.as_str()).or_default().push((p, k));
                            }
                        }
                        pending.entry(gate).or_default().push((p, k));
                    }
                }
            }
        }
        for &(p, k, scope) in by_member.get(w).map_or(&[][..], Vec::as_slice) {
            if scope & bit != 0 {
                hit.push((p, k));
            }
        }
        // (a member of a reached impl, by its name: its impl's members are looked at when the impl is reached. A pub
        //  one by a word of any transitive dependent: a crate calls the methods of a value whose type's crate it cannot name,
        //  `spin::lock_api::new(7u8).get()` lock_api's)
        for &(p, k) in by_method.get(w).map_or(&[][..], Vec::as_slice) {
            let call = read_call.get(w).copied().unwrap_or(0);
            let visible = call & if items(p)[k].is_pub { can_call[p] } else { 1 << p } != 0;
            if visible && items(p)[k].parent.is_some_and(|i| seen_item.contains(&(p, i))) && !seen_item.contains(&(p, k)) {
                hit.push((p, k));
            }
        }
        for &(p, k) in by_trait_fn.get(w).map_or(&[][..], Vec::as_slice) {
            let read = read_in.get(w).copied().unwrap_or(0);
            let visible = read & if items(p)[k].is_pub { !0 } else { 1 << p } != 0;
            if visible && items(p)[k].parent.is_some_and(|i| seen_item.contains(&(p, i))) && !seen_item.contains(&(p, k)) {
                hit.push((p, k));
            }
        }
        if let Some(v) = pending.remove(w) {
            for (p, k) in v {
                if seen_item.contains(&(p, k)) {
                    continue;
                }
                if trait_ok(items(p)[k].gate.as_deref().unwrap(), &read_in, &read_as_path) {
                    hit.push((p, k));
                } else {
                    waiting.push((p, k));
                }
            }
            if !waiting.is_empty() {
                pending.entry(w).or_default().append(&mut waiting);
            }
        }
        for &(p, k) in &leaf_hit {
            if !seen_leaf.insert((p, k, w)) {
                continue;
            }
            if seen_item.insert((p, k)) {
                reached.push((deps[p], k));
                if why.is_some() {
                    item_via.insert((p, k), (w, from));
                }
            }
            let it = &items(p)[k];
            for (key, words) in it.keys.iter().flatten().zip(&it.key_paths) {
                if key != w {
                    continue;
                }
                for x in words {
                    if KEYWORDS.contains(&x.as_str()) {
                        continue;
                    }
                    let any = read_in.entry(x.as_str()).or_default();
                    let new_any = *any & (1 << p) == 0;
                    *any |= 1 << p;
                    let bits = read_as_path.entry(x.as_str()).or_default();
                    let new_path = std::mem::replace(bits, *bits | 1 << p) & (1 << p) == 0;
                    *read_call.entry(x.as_str()).or_default() |= 1 << p;
                    if new_any || new_path {
                        if why.is_some() {
                            word_via.entry((x.as_str(), p)).or_insert((p, k));
                        }
                        work.push((x.as_str(), p, true));
                    }
                }
            }
        }
        let mut h = 0;
        while h < hit.len() {
            let (p, k) = hit[h];
            h += 1;
            if !seen_item.insert((p, k)) {
                continue;
            }
            reached.push((deps[p], k));
            if why.is_some() {
                item_via.insert((p, k), (w, from));
            }
            // (an impl's members whose names were read before it was reached; a trait's provided fns so with trait_fns,
            //  else each)
            let trait_item = !items(p)[k].is_impl;
            for m in k + 1..items(p).len() {
                let x = &items(p)[m];
                if x.parent != Some(k) {
                    break;
                }
                if trait_item && !trait_fns {
                    hit.push((p, m));
                    continue;
                }
                let reads = if trait_item { &read_in } else { &read_call };
                let read = x.names.first().and_then(|name| reads.get(name.as_str())).copied().unwrap_or(0);
                let scope = if trait_item { !0 } else { can_call[p] };
                if read & if x.is_pub { scope } else { 1 << p } != 0 {
                    hit.push((p, m));
                }
            }
            let it = &items(p)[k];
            let sig = sig_only.is_some_and(|s| s[p].get(k).copied().unwrap_or(false));
            for (q, (x, &path)) in it.idents.iter().zip(it.path_idents.iter().chain(std::iter::repeat(&true))).enumerate() {
                if KEYWORDS.contains(&x.as_str()) || sig && !it.sig_idents.get(q).copied().unwrap_or(true)
                    || ATTRIBUTES.contains(&x.as_str()) && !path && !it.dot_idents.get(q).copied().unwrap_or(false) {
                    continue;
                }
                let any = read_in.entry(x.as_str()).or_default();
                let new_any = *any & (1 << p) == 0;
                *any |= 1 << p;
                let new_path = path && {
                    let bits = read_as_path.entry(x.as_str()).or_default();
                    std::mem::replace(bits, *bits | 1 << p) & (1 << p) == 0
                };
                let new_call = (path || it.dot_idents.get(q).copied().unwrap_or(false)) && {
                    let bits = read_call.entry(x.as_str()).or_default();
                    std::mem::replace(bits, *bits | 1 << p) & (1 << p) == 0
                };
                if new_any || new_path || new_call {
                    if why.is_some() {
                        word_via.entry((x.as_str(), p)).or_insert((p, k));
                    }
                    work.push((x.as_str(), p, path));
                }
            }
        }
    }
    if let Some(target) = &why {
        let text = |p: usize, k: usize| {
            let it = &items(p)[k];
            format!("{}[{}] {:?}", crates[deps[p]].name, k, &it.names[..it.names.len().min(4)])
        };
        for (p, k) in seen_item.iter().copied().filter(|&(p, k)| items(p)[k].names.first().is_some_and(|x| x == target)).take(3) {
            let mut at = (p, k);
            let mut line = text(p, k);
            for _ in 0..40 {
                let Some(&(w, from)) = item_via.get(&at) else { break };
                line.push_str(&format!(" <- `{w}`"));
                let Some(&src) = word_via.get(&(w, from)) else { line.push_str(" <- own"); break };
                at = src;
                line.push_str(&format!(" in {}", text(src.0, src.1)));
            }
            eprintln!("why {line}");
        }
    }
    // Save a superset of the names that can do more work at this
    // fixed point. An added word originates in the caller, so a private
    // use (Via::Own) cannot read a new leaf. Include every trait gate
    // and member: two additions together could enable a pending impl.
    if let Some(watch) = watch {
        let mut names: Vec<&str> = by_name.iter().filter_map(|(&name, v)| {
            v.iter().any(|&(_, _, via)| !matches!(via, Via::Own)).then_some(name)
        }).collect();
        names.extend(traits.keys().copied());
        // Even a trait with no open impl can affect trait_ok.
        for (_, members, _) in traits.values().flatten() {
            names.extend(members.iter().map(String::as_str));
        }
        names.extend(pending.keys().copied());
        for (&name, v) in &by_trait_fn {
            if v.iter().any(|&(p, k)| items(p)[k].is_pub && !seen_item.contains(&(p, k))) {
                names.push(name);
            }
        }
        names.sort_unstable();
        names.dedup();
        // An unreached public inherent method can only be activated by a call.
        // Keep it separate from names which also matter as ordinary paths.
        let mut methods: Vec<&str> = by_method.iter().filter_map(|(&name, v)| {
            v.iter().any(|&(p, k)| items(p)[k].is_pub && !seen_item.contains(&(p, k))).then_some(name)
        }).collect();
        methods.sort_unstable();
        watch.push('\t');
        for name in names {
            watch.push_str(name);
            watch.push('\t');
        }
        for name in methods {
            watch.push('.');
            watch.push_str(name);
            watch.push('\t');
        }
    }
    reached.sort_unstable();
    if std::env::var_os("ZUSTC_DEBUG_REACH").is_some() {
        let mut cnt: FxMap<String, usize> = FxMap::default();
        let mut by_crate: FxMap<&str, usize> = FxMap::default();
        for &(j, k) in &reached {
            let it = &dep_items[j].as_ref().unwrap()[k];
            *cnt.entry(it.names.first().cloned().unwrap_or_default()).or_default() += 1;
            *by_crate.entry(crates[j].name.as_str()).or_default() += 1;
        }
        let mut v: Vec<(usize, String)> = cnt.into_iter().map(|(a, b)| (b, a)).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        let mut cr: Vec<(usize, &str)> = by_crate.into_iter().map(|(a, b)| (b, a)).collect();
        cr.sort_unstable_by(|a, b| b.cmp(a));
        eprintln!("reach {}: {} items, top {:?}, by crate {:?}", c.name, reached.len(), &v[..v.len().min(12)], cr);
        // (by kind: an impl's member, a trait's impl gated by it, an open impl, an inherent impl, a use, any other)
        let mut kinds = [0usize; 6];
        for &(j, k) in &reached {
            let it = &dep_items[j].as_ref().unwrap()[k];
            let kind = if it.parent.is_some() { 0 } else if it.gate.is_some() { 1 } else if it.open_trait.is_some() { 2 } else if it.is_impl { 3 } else if it.is_use { 4 } else { 5 };
            kinds[kind] += 1;
        }
        eprintln!("reach {} by kind: members {}, gated impls {}, open impls {}, other impls {}, uses {}, others {}", c.name, kinds[0], kinds[1], kinds[2], kinds[3], kinds[4], kinds[5]);
    }
    reached
}

/// The items of the dependencies' interfaces (dep_items, of the crates deps) reachable by name from the identifiers of
/// own, by (crate, item), in order: reached by any of their names, wherever it is written (ZUSTC_REACH_OR)
fn reach_by_any_name(c: &CrateSpec, words: &ReachWords, deps: &[usize], dep_items: &[Option<Vec<crate::stub::StubItem>>]) -> Vec<(usize, usize)> {
    // (name → (crate, item))
    let mut by_name: FxMap<String, Vec<(usize, usize)>> = FxMap::default();
    for &j in deps {
        for (k, it) in dep_items[j].as_ref().unwrap().iter().enumerate() {
            for nm in &it.names {
                by_name.entry(nm.clone()).or_default().push((j, k));
            }
        }
    }
    // (a trait with an impl for a type of no crate, `impl Nb for u8` / `impl<T> Ext for T`, is also found by its
    // methods' names: a kept body's `5u8.nn()` names neither the trait nor a type that would lead to the impl)
    let open: FxSet<&str> = deps.iter().flat_map(|&j| dep_items[j].as_ref().unwrap().iter()).filter_map(|it| it.open_trait.as_deref()).collect();
    for &j in deps {
        for (k, it) in dep_items[j].as_ref().unwrap().iter().enumerate() {
            if !it.methods.is_empty() && it.names.first().is_some_and(|n| open.contains(n.as_str())) {
                for m in &it.methods {
                    by_name.entry(m.clone()).or_default().push((j, k));
                }
            }
        }
    }
    let mut seen_name: FxSet<String> = FxSet::default();
    let mut work: Vec<String> = vec![];
    for (w, _) in words.sorted() {
        if seen_name.insert(w.to_string()) {
            work.push(w.to_string());
        }
    }
    let mut reached: Vec<(usize, usize)> = vec![];
    let mut seen_item: FxSet<(usize, usize)> = FxSet::default();
    while let Some(w) = work.pop() {
        let Some(v) = by_name.get(&w) else { continue };
        for &(j, k) in v {
            if !seen_item.insert((j, k)) {
                continue;
            }
            reached.push((j, k));
            for x in &dep_items[j].as_ref().unwrap()[k].idents {
                if seen_name.insert(x.clone()) {
                    work.push(x.clone());
                }
            }
        }
    }
    reached.sort_unstable();
    if std::env::var_os("ZUSTC_DEBUG_REACH").is_some() {
        let mut cnt: FxMap<String, usize> = FxMap::default();
        for &(j, k) in &reached {
            let it = &dep_items[j].as_ref().unwrap()[k];
            *cnt.entry(it.names.first().cloned().unwrap_or_default()).or_default() += 1;
        }
        let mut v: Vec<(usize, String)> = cnt.into_iter().map(|(a, b)| (b, a)).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        eprintln!("reach {}: {} items, top {:?}", c.name, reached.len(), &v[..v.len().min(12)]);
    }
    reached
}

/// The key of a crate's kept reach (reach_by_name): each dependency's name and interface (item_keys, dep_stub_items'
/// key of its text). The reach keeps the words it was found from (ReachWords)
/// (bodies: the crate's record of the dependency bodies its builds leave out (session/bodies.rs), as read: the reach
/// reads only the signatures of the fns whose bodies it leaves out)
fn reach_key(cid: &impl std::hash::Hash, deps: &[usize], crates: &[CrateSpec], item_keys: &[Option<String>], bodies: Option<&[u8]>, trait_fns: bool, stable: bool) -> String {
    let mut h = KeyHasher::new();
    h.add(cid);
    h.add("reach by name 9");
    h.add(&stable);
    h.add(&std::env::var_os("ZUSTC_REACH_OR").is_some());
    h.add(&trait_fns);
    for &j in deps {
        h.add(&crates[j].name);
        h.add(&item_keys[j]);
    }
    if let Some(b) = bodies {
        h.add(&crate::key::text_key(b));
    }
    key_hex(h.finish())
}

/// The file a crate's reach is kept in: a check's apart (reach_by_name's trait_fns), so that checks and builds keep each
/// their own
fn reach_file_name(name: &str, trait_fns: bool) -> String {
    format!("{name}.{}", if trait_fns { "check-reach" } else { "reach" })
}

/// Keep a native application binary's full dependency layout stable
/// across source edits. It can then reuse the same reach, program,
/// item offsets and caller keys even when the body record changes.
/// For a single dependency pruning bodies has no cross-crate layout
/// fanout, so retain the usual body pruning and retry behavior.
fn stable_binary(c: &CrateSpec, deps: &[usize], opts: &Options) -> bool {
    !c.lib && !c.test && !c.shared && !opts.no_cache && opts.module_writer.is_none()
        && deps.len() > 1 && opts.target == crate::target::Target::X86_64Linux
        && (!opts.opt || !opts.test && !c.cap_lints && !opts.prefer_minclif)
}

/// A crate's reach (reach_by_name): (crate, item, the item's hash) of every item reached when every body is read,
/// and of those reached when the bodies the record leaves out are not, if it leaves out any (`part`: what a build
/// that leaves them out reads; `full`, what one with every body does)
#[derive(Clone, PartialEq, Debug)]
struct Reach {
    /// Tab-delimited candidate names. Empty when using the general lookup.
    watch: String,
    full: Vec<(usize, usize, Key)>,
    part: Option<Vec<(usize, usize)>>,
}

impl Reach {
    fn excludes(&self, name: &str, mask: u8) -> bool {
        !self.watch.is_empty() && !self.watch.contains(&format!("\t{name}\t"))
            && (mask & 4 == 0 || !self.watch.contains(&format!("\t.{name}\t")))
    }
}

#[cfg(test)]
#[test]
fn reach_uses_transitive_callers_and_excludes_unrelated_aliases() {
    let file = std::env::temp_dir().join(format!("zust-reach-callers-{}.txt", std::process::id()));
    std::fs::write(&file, "lib left left.rs\nlib mid mid.rs left\nlib right right.rs\nbin app main.rs mid right\n").unwrap();
    let crates = read_workspace(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    let deps = [0, 1, 2];
    let items = [
        Some(crate::stub::items("pub struct A; impl A { pub fn run(&self) {} pub fn hint(&self) {} pub fn touch(&self) {} } impl Clone for A { fn clone(&self) -> A { A } }")),
        Some(crate::stub::items("pub fn get() -> left::A { loop {} }")),
        Some(crate::stub::items("pub struct B; pub type A = B; impl Clone for A { fn clone(&self) -> B { B } } impl B { pub fn touch(&self) {} pub fn new<T>() -> B { B } } pub fn call(x: B) { x.touch() }")),
    ];
    let has = |src: &str, dep: usize, name: &str| {
        let words = ReachWords::of(&crates[3], src, &deps, &crates);
        reach_by_name(&crates[3], &words, &deps, &crates, &items, None, false, None)
            .into_iter().any(|(p, k)| p == dep && items[p].as_ref().unwrap()[k].names.first().is_some_and(|w| w == name))
    };
    let both = "fn main() { mid::get().run(); right::call(right::B); }";
    assert!(has(both, 0, "run"));
    let path = "fn main() { std::hint::black_box(mid::get()); }";
    let call = "fn main() { mid::get().hint(); }";
    assert!(!has(path, 0, "hint"));
    assert!(has(call, 0, "hint"));
    assert!(has("fn main() { right::B::new::<i32>(); }", 2, "new"));
    assert!(has("fn main() { let _ = right::B::touch; }", 2, "touch"));
    let words = |s| ReachWords::of(&crates[3], s, &deps, &crates);
    let kept = words(path);
    assert_eq!(ReachWords::decode(&kept.encode()), Some(kept.clone()));
    // Promoting the very same name to a call must invalidate the cached reach.
    assert!(!kept.covers(&words("hint")));
    assert!(!kept.covers(&words("std::hint::<i32>")));
    assert!(!kept.covers(&words(call)));
    assert!(has(both, 2, "touch"));
    assert!(!has(both, 0, "touch"));
    assert!(has("fn main() { right::B.clone(); }", 2, "Clone"));
    assert!(!has("fn main() { right::B.clone(); }", 0, "Clone"));
}

#[cfg(test)]
#[test]
fn kept_binary_reach_detects_dependencies_and_validates_the_record() {
    let dir = std::env::temp_dir().join(format!("zust-reach-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ws");
    std::fs::write(&file, "lib dep lib.rs\nbin app main.rs dep\n").unwrap();
    let crates = read_workspace(&file).unwrap();
    let dep = r#"use std::convert::identity;
pub struct A;
pub trait Tr { fn call(&self); }
impl A { pub fn run(&self) {} pub fn another(&self) {} }
impl Tr for A { fn call(&self) {} }
pub fn unused() {}
"#;
    let deps = [0];
    let items = [Some(crate::stub::items(dep))];
    let measure = |text: &str| {
        let words = ReachWords::of(&crates[1], text, &deps, &crates);
        let mut watch = String::new();
        let full = reach_by_name(&crates[1], &words, &deps, &crates, &items, None, false, Some(&mut watch))
            .into_iter().map(|(i, k)| (i, k, items[i].as_ref().unwrap()[k].hash)).collect();
        (words, Reach { watch, full, part: None })
    };
    let (base, reach) = measure("fn main() { dep::A.run(); }");
    let path = dir.join("app.reach");
    write_reach(&path, "key", &base, &deps, &reach);
    let (old, kept) = read_reach(&path, "key", &deps).unwrap();
    assert_eq!(base, old);
    assert_eq!(reach, kept);
    if std::env::var_os("ZUSTC_REACH_OR").is_none() {
        for (call, local) in [("let temp = 0;", true), ("std::convert::identity(42);", true),
            ("std::another::f();", true), ("dep::A::another(&dep::A);", false),
            ("dep::A.another();", false), ("dep::unused();", false), ("dep::A.call();", false),
            ("use dep::*;", false)]
        {
            let (changed, new) = measure(&format!("fn main() {{ dep::A.run(); {call} }}"));
            let reusable = old.additions_are_local(&changed, |w, mask| kept.excludes(w, mask));
            assert_eq!(reusable, local, "{call}");
            if reusable { assert_eq!(new.full, kept.full); }
        }
    }
    let bytes = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, bytes.replace("run", "new")).unwrap();
    assert!(read_reach(&path, "key", &deps).is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

/// A reach write_reach kept under key: the words it was found from, and (crate, item, the item's hash), each crate by its
/// place in deps (a line marked `-`: an item of the full reach only)
fn read_reach(path: &std::path::Path, key: &str, deps: &[usize]) -> Option<(ReachWords, Reach)> {
    read_kept_reach(path, deps).filter(|(k, _, _)| k == key).map(|(_, words, reach)| (words, reach))
}

/// read_reach under whichever key it was kept (the first line's)
fn read_kept_reach(path: &std::path::Path, deps: &[usize]) -> Option<(String, ReachWords, Reach)> {
    let text = std::fs::read_to_string(path).ok()?;
    let (body, digest) = text.rsplit_once('\n')?;
    if Key::from_str_radix(digest, 16).ok()? != crate::key::text_key(body.as_bytes()) { return None; }
    let (key, rest) = body.split_once('\n')?;
    let (words, rest) = rest.split_once('\n')?;
    let (watch, rest) = rest.split_once('\n')?;
    let (has_part, rest) = match rest.split_once('\n')? {
        ("part", rest) => (true, rest),
        ("full", rest) => (false, rest),
        _ => return None,
    };
    let words = ReachWords::decode(words)?;
    let mut part = vec![];
    let full = rest.lines().map(|line| {
        let mut f = line.split(' ');
        let at: usize = f.next()?.parse().ok()?;
        let k = f.next()?.parse().ok()?;
        let hash = Key::from_str_radix(f.next()?, 16).ok()?;
        let j = *deps.get(at)?;
        match f.next() {
            None => part.push((j, k)),
            Some("-") => {}
            Some(_) => return None,
        }
        f.next().is_none().then_some((j, k, hash))
    }).collect::<Option<Vec<_>>>()?;
    Some((key.to_string(), words, Reach { watch: watch.to_owned(), full, part: has_part.then_some(part) }))
}

fn write_reach(path: &std::path::Path, key: &str, words: &ReachWords, deps: &[usize], reach: &Reach) {
    use std::fmt::Write;
    let mut out = String::with_capacity(key.len() + 1 + reach.full.len() * 40);
    out.push_str(key);
    out.push('\n');
    out.push_str(&words.encode());
    out.push('\n');
    out.push_str(&reach.watch);
    out.push('\n');
    out.push_str(if reach.part.is_some() { "part\n" } else { "full\n" });
    let in_part: FxSet<(usize, usize)> = reach.part.iter().flatten().copied().collect();
    for &(j, k, hash) in &reach.full {
        let Some(at) = deps.iter().position(|&d| d == j) else { return };
        let mark = if reach.part.is_some() && !in_part.contains(&(j, k)) { " -" } else { "" };
        let _ = writeln!(out, "{at} {k} {hash:x}{mark}");
    }
    let digest = crate::key::text_key(out.as_bytes());
    let _ = write!(out, "\n{digest:x}");
    let _ = crate::fsw::write(path, out);
}

/// Creates a directory (and its parents) (in place of std::fs::create_dir_all: zustc's std does not have it)
fn mkdir_all(dir: &std::path::Path) -> R<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let s = format!("{}", dir.display());
    let b = s.as_bytes();
    for i in 1..=b.len() {
        if i == b.len() || b[i] == b'/' {
            let p = format!("{}\0", &s[..i]);
            // SAFETY: a NUL-terminated string
            unsafe { c_mkdir(p.as_bytes().as_ptr(), 0o755) };
        }
    }
    if dir.is_dir() { Ok(()) } else { Err(format!("{}: cannot create the directory", dir.display())) }
}

/// The variables of a crate's environment whose values are paths of the project (zago's): see add_crate_cfg
const PATH_ENV: [&str; 3] = ["OUT_DIR", "CARGO_MANIFEST_DIR", "CARGO_MANIFEST_PATH"];

/// The lints a crate's text or its dependencies' macros name that ask for its macro spans (the editions of the macros'
/// definitions)
const LINT_CONTEXT: [&str; 6] = ["deprecated_safe_2024", "rust_2024_compatibility", "trivial_casts", "trivial_numeric_casts", "unsafe_op_in_unsafe_fn", "explicit_outlives_requirements"];

/// Look for an allocator in configured source. Skip macro definitions and
/// arguments, which can contain arbitrary tokens resembling an attribute.
fn declares_allocator(text: &str) -> bool {
    let bytes = text.as_bytes();
    if memchr::memmem::find(bytes, b"global_allocator").is_none() {
        return false;
    }
    let toks = crate::lexer::tokenize(bytes);
    let close = delimiter_ends(bytes, &toks);
    let word = |i: usize| toks.get(i).map_or("", |&(_, a, b)| &text[a..b]);
    let mut i = 0;
    while i < toks.len() {
        if word(i) == "!" && i > 0 && toks[i - 1].0 == 0 {
            let open = if word(i - 1) == "macro_rules" { i + 2 } else { i + 1 };
            if let Some(&end) = close.get(open).filter(|&&n| n < toks.len()) {
                i = end + 1;
                continue;
            }
        }
        if word(i) == "#" && word(i + 1) == "[" && word(i + 2) == "global_allocator" && word(i + 3) == "]" {
            return true;
        }
        i += 1;
    }
    false
}

/// What the workspace build reads of a crate's loaded text: its key, whether it names a PATH_ENV variable, whether it
/// may use `file!()`, and whether it names each of LINT_CONTEXT. Made when the crate is loaded and kept with its loading
/// (write_load_cache): a dependency's text, megabytes, is not hashed and searched again by each build that reads it
#[derive(Clone, Copy, PartialEq, Debug)]
struct TextFacts {
    key: Key,
    path_env: bool,
    file_macro: bool,
    allocator: bool,
    lints: [bool; LINT_CONTEXT.len()],
}

impl TextFacts {
    /// As a word of the load cache's first line (cached_load): the key's hex, `:`, the flags in hex
    fn to_word(self) -> String {
        let mut bits = self.path_env as u16 | (self.file_macro as u16) << 1 | (self.allocator as u16) << 2;
        for (i, &on) in self.lints.iter().enumerate() {
            bits |= (on as u16) << (3 + i);
        }
        bits |= 1 << (3 + self.lints.len());
        format!("{}:{bits:x}", key_hex(self.key))
    }

    fn of_word(w: &str) -> Option<TextFacts> {
        let (k, b) = w.split_once(':')?;
        // The high bit records the lint count. Recompute older records
        // that do not contain the unsafe_op_in_unsafe_fn flag.
        let bits = u16::from_str_radix(b, 16).ok().filter(|&b| b >> (3 + LINT_CONTEXT.len()) == 1)?;
        let key = parse_hex(k).filter(|_| k.len() == 32)?;
        let lints = std::array::from_fn(|i| bits & (1 << (3 + i)) != 0);
        Some(TextFacts { key, path_env: bits & 1 != 0, file_macro: bits & 2 != 0, allocator: bits & 4 != 0, lints })
    }

    fn of(text: &str) -> TextFacts {
        TextFacts {
            key: crate::key::text_key(text.as_bytes()),
            path_env: names_path_env(text),
            file_macro: crate::macros::may_use_file_macro(text),
            allocator: declares_allocator(text),
            lints: LINT_CONTEXT.map(|lint| memchr::memmem::find(text.as_bytes(), lint.as_bytes()).is_some()),
        }
    }
}

/// Whether a crate's text names one of PATH_ENV (`env!("OUT_DIR")`)
fn names_path_env(text: &str) -> bool {
    let t = text.as_bytes();
    memchr::memmem::find(t, b"OUT_DIR").is_some() || memchr::memmem::find(t, b"CARGO_MANIFEST_").is_some()
}

/// A display name for a fingerprint: without the build's directory, which names the project (zago's proc-macro stubs
/// are there)
fn portable_display<'a>(f: &'a str, out_dir: &str) -> &'a str {
    match f.strip_prefix(out_dir) {
        Some(rest) if !out_dir.is_empty() && (rest.starts_with('/') || rest.starts_with('\\')) => rest,
        _ => f,
    }
}

/// A crate's edition, features, cfgs and compile-time environment, for its fingerprints (and its dependents': a `cfg!` or an
/// `env!($k)` in a macro_rules! body is only evaluated after expansion, so the text alone does not show a change of
/// them)
/// (paths: whether the crate or a dependency of it names a variable of PATH_ENV in its text. If none does, their
/// values (paths of the project) are left out: the fingerprints then name nothing of the project, and the crate can
/// come from the store shared by projects. An `include!` of a file in `OUT_DIR` is in the text already, expanded)
fn add_crate_cfg(h: &mut KeyHasher, c: &CrateSpec, opts: &Options, paths: bool) {
    // (the lists as they are: no string built for each, as every no-op build computes this)
    h.add(&c.edition.unwrap_or(opts.edition));
    h.add(&c.features);
    h.add(&c.cfgs);
    if paths {
        h.add(&c.env);
    } else {
        h.add(&(c.env.len() as u64));
        for (k, v) in &c.env {
            h.add(k);
            if !PATH_ENV.contains(&k.as_str()) {
                h.add(v);
            }
        }
    }
    if c.test || opts.test {
        // Macro expansion can remove a generated #[test] function without changing the input text.
        h.add("test harness");
    }
    if c.cap_lints {
        // (the lints its expansion checks fail nothing: CfgSet::cap_lints)
        h.add("cap lints");
    }
    // (and the names it gives its dependencies: its paths, and its dependents' through its items, mean other crates)
    h.add(&c.aliases);
    if !c.derive_helpers.is_empty() {
        h.add(&c.derive_helpers);
    }
    // (a proc macro's dylib: what it was built from, or its path and time, also when it is rebuilt in place)
    if let Some(k) = c.proc_macro.as_ref().and(c.proc_macro_key.as_ref()) {
        h.add(k);
    } else if let Some(artifact) = &c.proc_macro {
        if let crate::pm::Artifact::Worker { macros, fallback, .. } = artifact {
            h.add("proc-macro worker");
            h.add(macros);
            h.add(&fallback.is_some());
        }
        let p = artifact.path();
        h.add(p.as_os_str());
        if let Ok(m) = std::fs::metadata(p) {
            h.add(&m.len());
            h.add(&m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos()));
        }
    }
}

/// The size and modification time (ns) of a file, or None for none there
fn file_stat(p: &std::path::Path) -> Option<(u64, u128)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((m.len(), t))
}

/// What a workspace build's no-op stamp (out_dir/zust-ws.stamp) records, besides its key: the files the loading read
/// or looked for (`mod x;`'s places, absent ones too) and the variables of the process's environment `env!` read
const WS_STAMP: &str = "zust-ws.stamp";
const WS_CHECK_INPUTS: &str = "zust-ws.check-inputs";

const WS_SEED: &str = "zust-ws.seed";

/// Files and process environment read when preparing a workspace or generated source.
#[derive(Default)]
pub struct WorkspaceInputs {
    pub files: Vec<std::path::PathBuf>,
    pub env: Vec<(String, Option<String>)>,
}

impl WorkspaceInputs {
    pub fn add_source_map(&mut self, map: &crate::srcmap::SrcMap) {
        self.files.extend(map.inputs.iter().chain(&map.probes).chain(&map.included).cloned());
    }

    pub fn read_stamp(path: &std::path::Path) -> Option<(String, Self)> {
        let stamp = std::fs::read_to_string(path).ok()?;
        let mut lines = stamp.lines();
        let key = lines.next()?.to_string();
        let mut inputs = Self::default();
        for l in lines {
            match l.split_once(' ') {
                Some(("f", p)) => inputs.files.push(p.into()),
                Some(("e", k)) => inputs.env.push((k.to_string(), std::env::var(k).ok())),
                _ => return None,
            }
        }
        Some((key, inputs))
    }

    /// Per-library outputs from a completed build may be used as a
    /// starting point. Only the workspace stamp can vouch for all inputs.
    pub fn can_seed_libraries(out_dir: &std::path::Path) -> bool {
        out_dir.join(WS_STAMP).is_file() || out_dir.join(WS_SEED).is_file()
    }

    pub fn from_workspace(out_dir: &std::path::Path) -> Option<Self> {
        Self::read_stamp(&out_dir.join(WS_STAMP)).map(|(_, inputs)| inputs)
    }

    /// Inputs the workspace stamp checks by metadata. Shared registry files
    /// are identified by path, except for generated files in OUT_DIR.
    pub fn changing_files(crates: &[CrateSpec]) -> impl Fn(&std::path::Path) -> bool + '_ {
        fn var<'a>(c: &'a CrateSpec, k: &str) -> Option<&'a str> {
            c.env.iter().find(|(n, _)| n == k).map(|(_, d)| d.as_str())
        }
        let pkgs: Vec<&str> = crates.iter().filter(|c| c.shared).filter_map(|c| var(c, "CARGO_MANIFEST_DIR")).collect();
        let outs: Vec<&str> = crates.iter().filter_map(|c| var(c, "OUT_DIR")).collect();
        move |f| {
            let f = f.as_os_str().as_encoded_bytes();
            !pkgs.iter().any(|d| path_under(f, d)) || outs.iter().any(|d| path_under(f, d))
        }
    }

    fn hash_into(&self, h: &mut KeyHasher) {
        self.hash_into_with(h, |_| true);
    }

    /// hash_into, the state of only the files `changing` names (the others by their paths)
    fn hash_into_with(&self, h: &mut KeyHasher, changing: impl Fn(&std::path::Path) -> bool) {
        for f in &self.files {
            h.add(&f.to_string_lossy());
            if changing(f) {
                h.add(&file_stat(f));
            }
        }
        for (k, v) in &self.env {
            h.add(k);
            h.add(v);
        }
    }

    pub fn fingerprint(&self, configuration: &impl std::hash::Hash) -> String {
        let mut h = KeyHasher::new();
        h.add(configuration);
        self.hash_into(&mut h);
        key_hex(h.finish())
    }

    /// An input changed during loading, or within the precision of a coarse timestamp.
    pub fn unchanged_since(&self, loaded_at: std::time::SystemTime, generated: &[&std::path::Path]) -> bool {
        let start = loaded_at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let late = |t: u128| t >= start || (t % 1_000_000_000 == 0 && t + 2_000_000_000 > start);
        !self.files.iter().any(|f| !generated.contains(&f.as_path()) && file_stat(f).is_some_and(|(_, t)| late(t)))
    }

    pub fn normalize(&mut self) -> bool {
        // Stamp the exact path bytes. Repeatedly decomposing these
        // paths into components is expensive in large workspaces.
        self.files.sort_unstable_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
        self.files.dedup_by(|a, b| a.as_os_str() == b.as_os_str());
        self.env.sort();
        self.env.dedup();
        // A variable read with two values changed during loading.
        !self.files.iter().any(|f| f.to_str().is_none_or(|p| p.contains(['\r', '\n'])))
            && !self.env.windows(2).any(|w| w[0].0 == w[1].0)
            && !self.env.iter().any(|(k, _)| k.contains(['\r', '\n', ' ']))
    }

    pub fn write_stamp(&self, path: &std::path::Path, mut text: String) {
        for f in &self.files {
            text.push_str("\nf ");
            text.push_str(f.to_str().unwrap_or_default());
        }
        for (k, _) in &self.env {
            text.push_str("\ne ");
            text.push_str(k);
        }
        text.push('\n');
        let _ = crate::fsw::write(path, text);
    }
}

impl Session {
    /// Recover the check fingerprints computed during a build. A matching
    /// build stamp identifies the inputs, but is never proof of a successful
    /// check: each crate must still match a previous successful check.
    fn checked_workspace(
        &self, crates: &[CrateSpec], order: &[usize], out_dir: &std::path::Path,
    ) -> Option<Vec<CrateCheck>> {
        let encoded = std::fs::read_to_string(out_dir.join(WS_CHECK_INPUTS)).ok()?;
        let (sum, data) = encoded.split_once('\n')?;
        if key_hex(crate::key::text_key(data.as_bytes())) != sum { return None; }
        let mut lines = data.lines();
        let binding = lines.next()?;
        let (prior, inputs) = WorkspaceInputs::read_stamp(&out_dir.join(WS_STAMP))?;
        if binding != prior { return None; }
        let separate = if prior.len() == 64 { Some(self.message_root(crates, order, false)?) } else { None };
        if self.ws_stamp_key(crates, order, out_dir, false, &inputs, separate)? != prior { return None; }
        let mut checks = Vec::with_capacity(order.len());
        let mut updates = vec![];
        for &i in order {
            let name = &crates[i].name;
            let line = lines.next()?;
            let (fp, discarded) = line.split_at_checked(32)?;
            let path = out_dir.join(format!("{name}.chk"));
            let old = std::fs::read_to_string(&path).ok()?;
            if old != fp {
                // Never replace cached diagnostics. As on the slow path, a
                // previously checked discarded integer can refresh the key.
                if old.len() != 32 || parse_hex(&old).is_none() || discarded.len() != 32
                    || std::env::var_os("ZUSTC_NO_DISCARDED_CACHE").is_some()
                    || std::fs::read(out_dir.join(format!("{name}.check-discarded"))).ok()? != parse_hex(discarded)?.to_le_bytes()
                {
                    return None;
                }
                updates.push((path, fp));
            }
            checks.push(CrateCheck { name: name.clone(), errors: vec![], blocked_by: None });
        }
        if lines.next().is_some() { return None; }
        for (path, fp) in updates {
            let _ = crate::fsw::write(path, fp);
        }
        if self.opts.time {
            for check in &checks {
                eprintln!("  {:<12} fresh (checked)", check.name);
            }
            eprintln!("  (check inputs from workspace stamp)");
        }
        Some(checks)
    }

    /// The key of the workspace stamp: the compiler and the settings, each crate as specified and configured, its
    /// fingerprint and object, each executable and what it was linked from, and the state of every file and variable
    /// the loading read (`env`: the values, as the loading saw them or as they are now). None if an object, a
    /// fingerprint or an executable is missing
    fn ws_stamp_key(
        &self, crates: &[CrateSpec], order: &[usize], out_dir: &std::path::Path, wasm: bool, inputs: &WorkspaceInputs,
        separate: Option<usize>,
    ) -> Option<String> {
        let mut h = KeyHasher::new();
        h.add("workspace stamp 3");
        // Every per-crate option is part of CrateSpec. Include the
        // shared inputs to workspace_cfg once, without cloning each
        // crate's environment or feature list on the no-op path.
        h.add(&self.opts.cfgs);
        h.add(&self.opts.edition);
        h.add(&self.opts.test);
        h.add(&self.opts.linker);
        h.add(&self.opts.target.id());
        h.add(&self.cid);
        h.add(&(self.opts.opt as u8));
        h.add(&self.opts.backend_id());
        h.add(&(wasm as u8));
        if wasm {
            h.add(&self.opts.module_archive_linker.is_some());
            h.add(&self.opts.component_module_writer.is_some());
        }
        let mut path = std::path::PathBuf::with_capacity(out_dir.as_os_str().len() + 64);
        let artifact = |path: &mut std::path::PathBuf, name: &str, ext: &str| {
            path.clear();
            path.push(out_dir);
            path.push(name);
            path.as_mut_os_string().push(ext);
        };
        for &i in order {
            let c = &crates[i];
            h.add(c);
            if c.proc_macro.is_some() {
                // A macro artifact can change at the same path.
                add_crate_cfg(&mut h, c, &self.opts, true);
            }
            artifact(&mut path, &c.name, ".fp");
            h.add(&std::fs::read_to_string(&path).ok()?);
            artifact(&mut path, &c.name, ".o");
            h.add(&file_stat(&path)?);
            if c.produces_linked_output(wasm) {
                let exe_name = c.exe.as_deref().unwrap_or(c.name.as_str());
                artifact(&mut path, exe_name, if wasm { ".wasm" } else { "" });
                h.add(&file_stat(&path)?);
                artifact(&mut path, exe_name, ".linked");
                h.add(&std::fs::read_to_string(&path).ok()?);
            }
        }
        let changing = WorkspaceInputs::changing_files(crates);
        let Some(i) = separate else {
            inputs.hash_into_with(&mut h, changing);
            return Some(key_hex(h.finish()));
        };
        // Bind the root separately, after all the other inputs, outputs,
        // and fingerprints. Comparing the first half alone never proves
        // freshness. It permits a validated data edit in that root.
        let root = &crates[i].root;
        h.add("direct input");
        h.add(&i);
        inputs.hash_into_with(&mut h, |path| path != root && changing(path));
        let mut key = key_hex(h.finish());
        h.add(&file_stat(root)?);
        key.push_str(&key_hex(h.finish()));
        Some(key)
    }

    /// Only a terminal native binary, not a dependency, can be edited
    /// independently of the other crates in this build.
    fn message_root(&self, crates: &[CrateSpec], order: &[usize], wasm: bool) -> Option<usize> {
        let i = *order.last()?;
        let c = &crates[i];
        (!wasm && !self.opts.opt && !self.opts.test && self.opts.store.is_none()
            && !c.lib && !c.shared && !c.test && !c.deps.is_empty()
            && crates.iter().all(|k| k.proc_macro.is_none() && k.native_archives.is_empty())).then_some(i)
    }

    fn message_edit(&self, c: &CrateSpec, out_dir: &std::path::Path) -> Option<()> {
        use std::io::Read;
        let mut text = String::new();
        std::fs::File::open(&c.root).ok()?.take(256 * 1024 + 1).read_to_string(&mut text).ok()?;
        if text.len() > 256 * 1024 || !text.contains("print") { return None; }
        let op = out_dir.join(format!("{}.o", c.name));
        let fp = std::fs::read_to_string(op.with_extension("fp")).ok()?;
        if fp.len() != 64 { return None; }
        let context = fp.get(..32)?;
        let fingerprint = |src: &str| format!("{context}{}", key_hex(crate::key::text_key(src.as_bytes())));
        messages::update(&op, &text, &fingerprint(&text), None, fingerprint)
    }

    /// The key of a crate's cached loading (out_dir/<name>.load): the compiler, the crate as specified and as configured
    /// for its loading, and the state of every file and variable the loading read
    fn load_key(&self, c: &CrateSpec, cfg: &crate::cfg::CfgSet, inputs: &WorkspaceInputs) -> Key {
        load_key(self.cid, c, cfg, inputs)
    }

    /// Keeps a crate's loading for the next build (cached_load): not one whose file changed while it was read
    /// (`loaded_at`, as the workspace stamp). Also one that `env!` / `include!` made (SrcMap::volatile, serde's and
    /// thiserror's `include!(concat!(env!("OUT_DIR"), "/private.rs"))`): what those read is in the key, the crate's
    /// variables (its CrateSpec), those of the process it read (`env`) and the files it included (SrcMap::included),
    /// by their stamps
    #[allow(clippy::too_many_arguments)]
    fn write_load_cache(
        &self, path: &std::path::Path, c: &CrateSpec, cfg: &crate::cfg::CfgSet, text: &str, map: &crate::srcmap::SrcMap,
        env: Vec<(String, Option<String>)>, loaded_at: std::time::SystemTime, facts: Option<TextFacts>,
    ) {
        if map.volatile && std::env::var_os("ZUSTC_NO_VOLATILE_LOAD_CACHE").is_some() {
            let _ = std::fs::remove_file(path);
            return;
        }
        let mut inputs = WorkspaceInputs { files: vec![], env };
        inputs.add_source_map(map);
        let Some(payload) = map.encode(text).filter(|_| inputs.normalize() && inputs.unchanged_since(loaded_at, &[])) else {
            let _ = std::fs::remove_file(path);
            return;
        };
        let mut listing = String::new();
        for f in &inputs.files {
            listing.push_str("f ");
            listing.push_str(f.to_str().unwrap_or_default());
            listing.push('\n');
        }
        for (k, _) in &inputs.env {
            listing.push_str("e ");
            listing.push_str(k);
            listing.push('\n');
        }
        let facts = facts.map_or_else(|| "-".to_string(), |f| f.to_word());
        let mut out = format!("zload2 {} {} {facts}\n", key_hex(self.load_key(c, cfg, &inputs)), listing.len()).into_bytes();
        out.extend_from_slice(listing.as_bytes());
        out.extend_from_slice(&payload);
        // (written whole, then put in place: another build reads either the old one or this)
        let temp = std::path::PathBuf::from(format!("{}.{}", path.display(), std::process::id()));
        let _ = crate::fsw::replace(temp.as_path(), path, &out);
    }

    /// Writes the workspace stamp for what this build loaded (`loaded_at`: when the loading started; a file changed
    /// since may have been read in either state, so no stamp. A time of whole seconds may be a file system's coarse
    /// one: then also none for one within 2 s before)
    fn write_ws_stamp(
        &self, crates: &[CrateSpec], order: &[usize], out_dir: &std::path::Path, wasm: bool,
        maps: &[Option<(String, crate::srcmap::SrcMap)>], env: &[(String, Option<String>)], loaded_at: std::time::SystemTime,
        check_inputs: Option<(&[String], &[Option<Key>])>,
    ) {
        let mut inputs = WorkspaceInputs { files: vec![], env: env.to_vec() };
        for (_, m) in maps.iter().flatten() {
            inputs.add_source_map(m);
        }
        inputs.files.extend(crates.iter().flat_map(|c| c.native_archives.iter()).filter(|path| path.is_absolute()).cloned());
        if !inputs.normalize() || !inputs.unchanged_since(loaded_at, &[]) {
            return;
        }
        let separate = self.message_root(crates, order, wasm).filter(|&i| {
            let Some((src, map)) = &maps[i] else { return false };
            let c = &crates[i];
            // A dependency may itself include the root. Test this before
            // the deduplication of paths can hide the second reader.
            src.len() <= 256 * 1024 && src.contains("print") && !map.volatile
                && map.inputs.len() == 1 && map.inputs[0] == c.root && map.probes.is_empty()
                && map.included.is_empty() && map.included_code.is_empty() && map.externs.is_empty()
                && !maps.iter().enumerate().any(|(j, m)| j != i && m.as_ref().is_some_and(|(_, m)|
                    m.inputs.iter().chain(&m.included).chain(&m.probes).any(|p| *p == c.root)))
                && out_dir.join(format!("{}.messages", c.name)).is_file()
                && std::fs::read(&c.root).is_ok_and(|b| crate::key::same_bytes(&b, src.as_bytes()))
        });
        let Some(key) = self.ws_stamp_key(crates, order, out_dir, wasm, &inputs, separate) else { return };
        if let Some((fps, discarded)) = check_inputs {
            let mut data = key.clone();
            for &i in order {
                data.push('\n');
                data.push_str(&fps[i]);
                if let Some(k) = discarded[i] { data.push_str(&key_hex(k)); }
            }
            let sum = key_hex(crate::key::text_key(data.as_bytes()));
            let _ = crate::fsw::write(out_dir.join(WS_CHECK_INPUTS), format!("{sum}\n{data}"));
        }
        inputs.write_stamp(&out_dir.join(WS_STAMP), key);
    }
}

impl Options {
    /// In a command-line workspace earlier libraries are also available to
    /// explicit Rust 2015 extern crate items, as with rustc's -L directory.
    /// Cargo's resolved CrateSpec graph does not use this lookup.
    pub fn read_workspace(&self, path: &std::path::Path) -> R<Vec<CrateSpec>> {
        let mut crates = read_workspace(path)?;
        let mut available = std::collections::HashSet::new();
        for c in &mut crates {
            if c.edition.unwrap_or(self.edition) == 2015 && !available.is_empty()
                && let Ok(src) = std::fs::read_to_string(&c.root)
                && src.contains("extern")
            {
                let mut items = vec![];
                crate::cfg::strip_noting(&src, &workspace_cfg(self, c), &mut None, &mut items);
                for (_, name) in crate::srcmap::crate_aliases(&src, &items) {
                    if available.contains(&name) && !c.deps.contains(&name) && !c.aliases.iter().any(|(a, _)| a == &name) {
                        c.deps.push(name);
                    }
                }
            }
            if c.lib {
                available.insert(c.name.clone());
            }
        }
        Ok(crates)
    }
}

fn workspace_cfg(opts: &Options, c: &CrateSpec) -> crate::cfg::CfgSet {
    crate::cfg::CfgSet {
        edition: c.edition.unwrap_or(opts.edition),
        test_harness: c.test || opts.test,
        cap_lints: c.cap_lints,
        crate_name: Some(c.env.iter().find(|(key, _)| key == "CARGO_CRATE_NAME")
            .map_or_else(|| c.name.clone(), |(_, value)| value.clone())),
        ..opts.cfg_of(&c.features, &c.cfgs, &c.env)
    }
}

/// `--test`'s crate: its source with the harness (crate::test_harness). A `#[test]` it cannot see (made by a
/// `macro_rules!`) is not run: the build says so
fn with_harness(src: &str, display: &str, cfg: &crate::cfg::CfgSet) -> String {
    // (the tests are collected from the source with its `macro_rules!` expanded, as the build expands them: a test a
    //  macro makes runs too. When the expansion fails here, the build reports it; the harness counts what it saw)
    let expanded = if src.contains("macro_rules!") { crate::macros::expand_cfg(src, Some(cfg)).ok().flatten() } else { None };
    let (out, unlisted) = crate::test_harness::apply_with(src, expanded.as_deref(), cfg.target.is_wasm());
    if unlisted > 0 {
        eprintln!("warning: {display}: {unlisted} `#[test]` function(s) made by a macro (counting each `#[$attr]` in a macro's body, which may be one) are not run yet (mizchi/zust#96)");
    }
    out
}

/// The contents of the synthetic module added by workspace loading, at their original columns.
fn unwrap_workspace_lib<'a>(src: &'a str, spec: &CrateSpec) -> &'a str {
    if spec.lib {
        if let Some(body) = src.strip_prefix("pub mod ").and_then(|s| s.strip_prefix(spec.name.as_str()))
            .and_then(|s| s.strip_prefix(" { ")).and_then(|s| s.trim_end().strip_suffix('}')) {
            return body;
        }
    }
    src
}

/// The public interface omits private declarations. Only after lookup
/// fails, check the defining crate's own expansion for an exact match.
/// This must never make a hidden declaration a candidate for lookup.
struct DependencyDiagnostics<'a> {
    crates: &'a [CrateSpec],
    loaded: &'a [Option<(String, crate::srcmap::SrcMap)>],
    deps: &'a [usize],
    files: HashMap<usize, Option<crate::parse::File>>,
}

impl DependencyDiagnostics<'_> {
    fn scope(&mut self, lib: &str, modules: &[&str], name: &str) -> Option<&[crate::parse::Item]> {
        let dep = *self.deps.iter().find(|&&k| self.crates[k].name == lib)?;
        let (source, _) = self.loaded.get(dep)?.as_ref()?;
        if !source.contains(name) { return None; }
        let file = self.files.entry(dep).or_insert_with(|| {
            crate::parse::parse_file(unwrap_workspace_lib(source, &self.crates[dep])).ok()
        }).as_ref()?;
        let mut scope = file.items.as_slice();
        for &module in modules {
            scope = scope.iter().find_map(|it| match &it.kind {
                crate::parse::ItemKind::Mod(name, Some(body)) if name == module => Some(body.as_slice()),
                _ => None,
            })?;
        }
        Some(scope)
    }

    fn explain(&mut self, d: &Diagnostic, source: &str, map: &crate::srcmap::SrcMap) -> Option<(usize, String)> {
        use crate::parse::ItemKind;
        let message = d.msg.as_str();
        if let Some(rest) = message.strip_prefix("no method named `") {
            let (member, rest) = rest.split_once("` found for `")?;
            let owner = rest.split_once('`')?.0;
            return Some((d.col, self.method(owner, member, true)?));
        }
        let (path, is_trait) = if let Some(name) = message.strip_prefix("cannot find trait `").and_then(|s| s.strip_suffix('`')) {
            let line = source.lines().nth(d.line.checked_sub(1)?)?;
            let path = line.trim_start().strip_prefix("impl ")?.split_whitespace().next()?;
            if path.rsplit_once("::")?.1 != name { return None; }
            (path, true)
        } else {
            let path = message.strip_prefix("cannot find value `")?.strip_suffix("` (unsupported path)")?;
            let (owner, member) = path.rsplit_once("::")?;
            if owner.contains("__") {
                return Some((d.col, self.method(owner, member, false)?));
            }
            (owner, false)
        };
        let (root, rest) = path.split_once("::")?;
        let lib = map.externs.iter().find_map(|(_, item)| {
            let (original, alias) = item.trim().trim_end_matches(';').split_once(" as ")?;
            (alias == root).then(|| original.split_whitespace().next_back()).flatten()
        }).unwrap_or(root);
        let mut parts: Vec<_> = rest.split("::").collect();
        let name = parts.pop()?;
        let scope = self.scope(lib, &parts, name)?;
        let kind = scope.iter().filter(|it| !it.vis).find_map(|it| match &it.kind {
            ItemKind::Trait(n, ..) if is_trait && n == name => Some("trait"),
            ItemKind::Enum(n, ..) if !is_trait && n == name => Some("enum"),
            _ => None,
        })?;
        let line = source.lines().nth(d.line.checked_sub(1)?)?;
        let col = line[..line.find(path)? + path.len() - name.len()].chars().count() + 1;
        Some((col, format!("{kind} `{name}` is private (E0603)")))
    }

    fn method(&mut self, owner: &str, member: &str, dot: bool) -> Option<String> {
        use crate::parse::{ItemKind, Ty};
        let (lib, path) = owner.split_once("__")?;
        let mut parts: Vec<_> = path.split("__").collect();
        let ty = parts.pop()?;
        let scope = self.scope(lib, &parts, member)?;
        // Require the type and the inherent impl in the same module. Leave
        // aliases, trait methods and conflicting specialized impls alone.
        if !scope.iter().any(|it| matches!(&it.kind, ItemKind::Struct(n, ..) | ItemKind::Enum(n, ..) | ItemKind::Union(n, ..) if n == ty)) {
            return None;
        }
        let mut found = None;
        for item in scope {
            let ItemKind::Impl(_, None, Ty::Path(None, path), items) = &item.kind else { continue };
            if path.segs.len() != 1 || path.segs[0].name != ty { continue; }
            for method in items {
                let ItemKind::Fn(sig, _) = &method.kind else { continue };
                if sig.name != member { continue; }
                if method.vis || found.is_some() || dot && sig.recv.is_none() { return None; }
                found = Some(if sig.recv.is_some() { "method" } else { "associated function" });
            }
        }
        Some(format!("{} `{member}` is private (E0624)", found?))
    }
}

/// A public alias can be imported like an ordinary name, but it cannot
/// be invoked as an attribute or tool path. Limit this check to direct
/// root imports and skip nested items and macro input token trees.
fn imported_attribute_error(source: &str, dependency: &str, lib: &str) -> Option<String> {
    // The four possible re-exports share a suffix. Search the interface
    // once, and still validate every candidate on tokens below.
    if !memchr::memmem::find_iter(dependency.as_bytes(), b" as").any(|at| {
        let head = &dependency[..at];
        head.ends_with("ignore") || head.ends_with("inline") || head.ends_with("rustfmt") || head.ends_with("clippy")
    }) {
        return None;
    }
    fn root_tokens(text: &str) -> Vec<(usize, &str)> {
        let tokens = crate::lexer::tokenize_shared(text.as_bytes());
        let ends = delimiter_ends(text.as_bytes(), &tokens);
        let mut result = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            let (_, a, b) = tokens[i];
            let s = &text[a..b];
            result.push((a, s));
            if matches!(s, "{" | "[" | "(") {
                if s == "[" && i > 0 && &text[tokens[i - 1].1..tokens[i - 1].2] == "#" {
                    for &(_, a, b) in tokens.iter().take(ends[i]).skip(i + 1).take(3) {
                        result.push((a, &text[a..b]));
                    }
                }
                i = ends[i].saturating_add(1);
            } else {
                i += 1;
            }
        }
        result
    }
    let exports = root_tokens(dependency);
    let mut own = None;
    for export in exports.windows(6) {
        let &[(_, "pub"), (_, "use"), (_, name), (_, "as"), (_, alias), (_, ";")] = export else { continue };
        let tool = matches!(name, "rustfmt" | "clippy");
        if (!tool && !matches!(name, "inline" | "ignore")) || !source.contains(alias)
            || exports.windows(2).any(|w| matches!(w[0].1, "mod" | "crate" | "macro") && w[1].1 == name)
        {
            continue;
        }
        let tokens = own.get_or_insert_with(|| root_tokens(source));
        if !tokens.windows(6).any(|w| matches!(w, &[(_, "use"), (_, root), (_, ":"), (_, ":"), (_, item), (_, ";")] if root == lib && (item == alias || item == "*"))) {
            continue;
        }
        for (i, &(_, token)) in tokens.iter().enumerate() {
            if token == "#" && tokens.get(i + 1)?.1 == "[" && tokens.get(i + 2)?.1 == alias
                && (!tool || tokens.get(i + 3)?.1 == ":" && tokens.get(i + 4)?.1 == ":")
            {
                let pos = crate::parse::pos_at(source, tokens[i + 2].0, crate::parse::Pos { line: 1, col: 0 });
                let kind = if tool { "tool module" } else { "built-in attribute" };
                return Some(format!("{}:{}: cannot use a {kind} through an import", pos.line, pos.col + 1));
            }
        }
    }
    None
}

/// In 2015 a dependency provided by the workspace is not in the extern
/// prelude. A use path starts at the crate root even in a nested block.
fn legacy_import_error(src: &str, map: &crate::srcmap::SrcMap, c: &CrateSpec) -> Option<String> {
    if c.deps.is_empty() || !src.contains("use") { return None }
    if !c.cap_lints && (src.contains("absolute_paths_not_starting_with_crate") || src.contains("rust_2018_compatibility"))
        && let Some(e) = written_syntax::check(src, 2015, &map.externs)
    {
        return Some(e);
    }
    if src.contains("macro_rules") || written_glob_use(src) { return None }
    let toks = crate::lexer::tokenize(src.as_bytes());
    let t = |i: usize| toks.get(i).map_or("", |&(_, a, b)| &src[a..b]);
    for (i, &(_, at, _)) in toks.iter().enumerate() {
        if t(i) != "use" || t(i + 2) != ":" || t(i + 3) != ":" { continue }
        let root = t(i + 1);
        if !c.deps.iter().any(|d| d == root) && !c.aliases.iter().any(|(a, _)| a == root) { continue }
        if (0..toks.len()).any(|j| matches!(t(j), "mod" | "enum" | "as" | "trait" | "struct") && t(j + 1) == root) { continue }
        if map.externs.iter().any(|(p, item)| {
            let name = item.trim_end_matches(';').split_whitespace().next_back().unwrap_or("");
            name == root && toks.iter().take_while(|t| t.1 < *p).fold(0i32, |n, &(_, a, b)| n + match &src[a..b] {
                "{" => 1, "}" => -1, _ => 0,
            }) == 0
        }) { continue }
        let line = memchr::memchr_iter(b'\n', &src.as_bytes()[..at]).count() + 1;
        let col = src[..toks[i + 1].1].rsplit('\n').next()?.chars().count() + 1;
        return Some(format!("{line}:{col}: unresolved import `{root}` (E0432)"));
    }
    None
}

/// A dependency with no reference in the configured root, including
/// explicit extern crate declarations erased by configuration. Leave
/// macro-generated imports and multi-file crates to name resolution.
fn unused_dependency(src: &str, map: &crate::srcmap::SrcMap, c: &CrateSpec) -> Option<String> {
    let lint = "unused_crate_dependencies";
    if c.deps.is_empty() || memchr::memmem::find(src.as_bytes(), lint.as_bytes()).is_none() || !parens::denied(parens::crate_levels_in_group(src, lint, lint, (0, false))) {
        return None;
    }
    let toks = crate::lexer::tokenize(src.as_bytes());
    let names: crate::fxhash::FxSet<_> = toks.iter().filter(|t| t.0 == 0).map(|&(_, a, b)| &src[a..b])
        .chain(extern_names(&map.externs)).collect();
    for dep in &c.deps {
        let name = c.aliases.iter().find(|(_, actual)| actual == dep).map_or(dep.as_str(), |(alias, _)| alias.as_str());
        if name == "self" || names.contains(name) || names.contains(dep.as_str()) {
            continue;
        }
        let at = toks.iter().find(|&&(_, a, b)| &src[a..b] == lint)?.1;
        let line = memchr::memchr_iter(b'\n', &src.as_bytes()[..at]).count() + 1;
        return Some(format!("{line}:1: extern crate `{name}` is unused in crate `{}`", c.name));
    }
    None
}

/// Exported macros are appended to the source for qualified calls, including
/// calls generated by other macros. A bare call in the original root still
/// needs a textual definition, a use import, or a macro_use binding.
fn extern_macro_error(
    source: &str, map: &crate::srcmap::SrcMap, owner: &CrateSpec,
    deps: &[usize], crates: &[CrateSpec], aliases: &[Option<Vec<(Vec<String>, String)>>],
) -> Option<String> {
    if map.externs.is_empty() || map.inputs.len() != 1 || !(source.contains('!') || source.contains("macro_use"))
        || !deps.iter().any(|&j| aliases[j].is_some())
    {
        return None;
    }
    let source = if owner.lib { source.strip_prefix(&format!("pub mod {} {{ ", owner.name))? } else { source };
    let mut text = source.to_string();
    for (at, item) in &map.externs {
        text.get(*at..at + item.len())?;
        text.replace_range(*at..at + item.len(), item);
    }
    let b = text.as_bytes();
    let toks = crate::lexer::tokenize(b);
    let close = delimiter_ends(b, &toks);
    let token = |i: usize| toks.get(i).map_or("", |&(_, a, e)| &text[a..e]);
    let report = |i: usize, message: String| {
        let prefix = &text[..toks[i].1];
        let line = memchr::memchr_iter(b'\n', prefix.as_bytes()).count() + 1;
        let col = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        format!("{line}:{col}: {message}")
    };
    let mut available = crate::fxhash::FxSet::default();
    let (glob, mut visible) = written_use_names(&text);
    let mut depth = 0;
    let mut calls = vec![];
    let mut i = 0;
    while i < toks.len() {
        match token(i) {
            "{" => depth += 1,
            "}" => depth -= 1,
            "macro_rules" if token(i + 1) == "!" && i + 3 < toks.len() => {
                visible.insert(token(i + 2));
                i = close[i + 3].saturating_add(1);
                continue;
            }
            "extern" if token(i + 1) == "crate" => {
                let name = token(i + 2);
                let actual = owner.aliases.iter().find(|(a, _)| a == name).map_or(name, |(_, n)| n.as_str());
                let Some(&j) = deps.iter().find(|&&j| crates[j].name == actual) else { i += 1; continue };
                let Some(paths) = &aliases[j] else { i += 1; continue };
                let exports: crate::fxhash::FxSet<_> = paths.iter()
                    .filter(|(path, _)| path.len() == 1).map(|(path, _)| path[0].as_str()).collect();
                available.extend(exports.iter().copied());
                let mut end = if i > 0 && token(i - 1) == "pub" { i - 1 } else { i };
                while end > 0 && token(end - 1) == "]" {
                    let open = (1..end).rev().find(|&o| close[o] == end - 1)?;
                    if token(open - 1) != "#" { break }
                    end = open - 1;
                    if token(open + 1) != "macro_use" { continue }
                    if depth > 0 {
                        return Some(report(i, "an `extern crate` loading macros must be at the crate root (E0468)".into()));
                    }
                    if token(open + 2) == "]" {
                        visible.extend(exports.iter().copied());
                    } else if token(open + 2) == "(" {
                        for n in open + 3..close[open + 2].min(toks.len()) {
                            if toks[n].0 != 0 { continue }
                            if !exports.contains(token(n)) && crates[j].proc_macro.is_none() && crates[j].deps.is_empty() {
                                return Some(report(n, format!("imported macro not found: `{}` (E0469)", token(n))));
                            }
                            visible.insert(token(n));
                        }
                    }
                }
            }
            _ if toks[i].0 == 0 && token(i + 1) == "!" && matches!(token(i + 2), "(" | "[" | "{") => {
                if i < 2 || token(i - 1) != ":" || token(i - 2) != ":" {
                    calls.push(i);
                }
                i = close[i + 2].saturating_add(1);
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    if !glob {
        for i in calls {
            let name = token(i);
            if available.contains(name) && !visible.contains(name) && !std_macro_reexport(&[b"std", name.as_bytes()]) {
                return Some(report(i, format!("cannot find macro `{name}` in this scope")));
            }
        }
    }
    None
}

/// The extern prelude's names of crate i's source (ws_source): `owner:alias=crate` for i and each of its dependency
/// crates, scoped to the crate that declares the dependency
fn externs_of(
    crates: &[CrateSpec], loaded: &[Option<(String, crate::srcmap::SrcMap)>], dep_loaded: &[Option<(String, crate::srcmap::SrcMap)>],
    i: usize, deps: &[usize], default_edition: u16,
) -> Vec<String> {
    let effective_edition = |c: &CrateSpec| c.edition.unwrap_or(default_edition);
    // Names in the extern prelude are scoped to the crate that declares
    // the dependency, including dependencies that keep their own name.
    let mut externs: Vec<String> = vec![];
    for &k in deps.iter().chain(std::iter::once(&i)) {
        let owner = if crates[k].lib { crates[k].name.as_str() } else { "" };
        externs.extend(crates[k].aliases.iter().map(|(a, n)| format!("{owner}:{a}={n}")));
        if effective_edition(&crates[k]) >= 2018 {
            externs.extend(crates[k].deps.iter().filter(|dep| !crates[k].aliases.iter().any(|(_, target)| target == *dep))
                .map(|name| format!("{owner}:{name}={name}")));
        }
        // (and the names its root gives them: `extern crate serde_core as serde;`. The item names the dependency
        // as the crate does, so by its own alias for one too)
        let its = if k == i { loaded[k].as_ref() } else { dep_loaded[k].as_ref().or(loaded[k].as_ref()) };
        for (a, n) in its.iter().flat_map(|x| x.1.crate_aliases.iter()) {
            let n = crates[k].aliases.iter().find(|x| x.0 == *n).map_or(n, |x| &x.1);
            // Unlike an implicit extern-prelude entry, an explicit item also
            // introduces a path relative to the declaring crate's root.
            externs.push(format!("{owner}:crate::{a}={n}"));
            let entry = format!("{owner}:{a}={n}");
            if !externs.contains(&entry) {
                externs.push(entry);
            }
        }
    }
    externs
}

/// Undo one line inserted strictly inside a source segment. All following
/// segments move in the joined text. Only continuations of the edited file
/// move in the physical source. The caller compares the result to the old key.
fn before_inserted_line(segs: &[(u32, u32, u32)], line: u32) -> Option<Vec<(u32, u32, u32)>> {
    let next = segs.partition_point(|&(start, _, _)| start <= line);
    let (start, file, _) = segs[next.checked_sub(1)?];
    if start == line || segs.get(next).is_none_or(|s| s.0 <= line.saturating_add(1)) {
        return None;
    }
    let mut old = segs.to_vec();
    for (start, id, physical) in &mut old[next..] {
        *start = start.checked_sub(1)?;
        if *id == file {
            *physical = physical.checked_sub(1).filter(|&n| n > 0)?;
        }
    }
    Some(old)
}

#[test]
fn undo_line_shifts_only_for_the_edited_source_file() {
    let current = [(1, 0, 1), (10, 1, 1), (15, 0, 9), (20, 2, 1), (30, 0, 13)];
    let old = before_inserted_line(&current, 4).unwrap();
    assert_eq!(old, [(1, 0, 1), (9, 1, 1), (14, 0, 8), (19, 2, 1), (29, 0, 12)]);
    let old = before_inserted_line(&current, 12).unwrap();
    assert_eq!(old, [(1, 0, 1), (10, 1, 1), (14, 0, 9), (19, 2, 1), (29, 0, 13)]);
    for line in [0, 1, 9, 10, 14, 30, u32::MAX] {
        assert!(before_inserted_line(&current, line).is_none());
    }
    assert!(before_inserted_line(&[], 1).is_none());
    assert!(before_inserted_line(&[(1, 0, 1), (7, 0, 1)], 3).is_none());
}

fn n_lines(s: &str) -> u32 {
    crate::newlines::count(s.as_bytes()) as u32
}

impl Session {
    /// Builds one crate (multiple files): follows `mod x;` from the root file
    pub fn build_path(&mut self, root: &std::path::Path, display: &str, output: &std::path::Path) -> R<BuildReport> {
        self.build_path_cached(root, display, output, None).map(|(report, _)| report)
    }

    /// A CLI build supplies the complete option and environment key. Do
    /// not open the function cache when the whole object can be reused.
    /// Returns the report and whether the object was reused directly.
    pub fn build_path_cached(
        &mut self, root: &std::path::Path, display: &str, output: &std::path::Path, cache: Option<(&std::path::Path, &str)>,
    ) -> R<(BuildReport, bool)> {
        let edits = cache.and_then(|(_, context)| literals::Cache::new(&self.opts, root, output, context));
        if let Some(hit) = edits.as_ref().and_then(|c| c.update(root, &self.opts, output)) {
            let mut map = crate::srcmap::SrcMap::single(display);
            map.inputs.push(root.to_owned());
            self.last_map = Some(map);
            return hit.map(|report| (report, true));
        }
        let (src, map) = crate::srcmap::load_crate(root, display, &self.opts.cfg_with(&self.opts.features))?;
        let src = if self.opts.test { with_harness(&src, display, &self.opts.cfg_with(&self.opts.features)) } else { src };
        self.ctx = CrateCtx { map: map.clone(), standalone_path: true, ..Default::default() };
        // (with one file, locations stay as `line:col:` (the caller adds the file name); so do the root file's in a
        // crate of one module whose other files are what `include!` put in)
        if !self.opts.no_cache && !map.volatile && map.inputs.len() == 1 {
            if src.len() >= 128 * 1024 {
                let mut path = output.as_os_str().to_owned();
                path.push(".front");
                self.sel.flat_path = Some((path.into(), self.cid));
            }
            // A body edit in a large standalone crate can reuse the same
            // signatures and layouts as a workspace build. Keep one slot
            // alongside the output, and still check the edited bodies.
            if src.len() >= 64 * 1024 && std::env::var_os("ZUSTC_NO_PROG_CACHE").is_none() {
                let mut path = output.as_os_str().to_owned();
                path.push(".prog");
                let path = std::path::PathBuf::from(path);
                if path != root && (!path.exists() || program_key(&path).is_some()) {
                    self.prog_path = Some(path);
                }
            }
        }
        let edits = edits.filter(|_| literals::Cache::direct(&map, root, &src));
        if let Some(hit) = edits.as_ref().and_then(|cache| image::update(self, &src, output, cache)) {
            self.finish_standalone_program();
            self.drop_ctx();
            self.last_map = Some(map);
            return hit.map(|report| (report, true));
        }
        if let Some((path, _)) = cache {
            self.load_cache(path);
        }
        let start = now_ns();
        let mut timer = Timer { on: self.opts.time, last: start, start };
        let r = self.build_with_edits(&src, output, edits.as_ref(), &mut timer).map_err(|e| {
            if map.files.len() == 1 {
                return e;
            }
            let e = self.ctx.map.relocate_err(&e);
            match e.strip_prefix(map.files[0].as_str()).and_then(|rest| rest.strip_prefix(':')) {
                Some(own) if map.inputs.len() == 1 && own.starts_with(|c: char| c.is_ascii_digit()) => own.to_string(),
                _ => e,
            }
        });
        self.finish_standalone_program();
        self.drop_ctx();
        self.finish_writes();
        self.last_map = Some(map);
        r.map(|report| (report, false))
    }

    /// The cache at `path`: as read beside the preparation (ws_cache_reads), or read here
    fn open_cache(&mut self, path: std::path::PathBuf) -> crate::build_cache::BuildCache {
        if let Some(k) = self.ws_cache_reads.iter().position(|(p, _)| *p == path) {
            let (_, h) = self.ws_cache_reads.swap_remove(k);
            if let Ok(c) = h.join() {
                return c;
            }
        }
        crate::build_cache::BuildCache::open(path.as_path())
    }

    /// A crate's source as build_one compiles it: its own (expanded) text, then the dependency crates' interfaces
    /// (pruned to what it reaches), with self.ctx set for it
    fn ws_source(
        &mut self,
        out_dir: &std::path::Path,
        crates: &[CrateSpec],
        loaded: &[Option<(String, crate::srcmap::SrcMap)>],
        dep_loaded: &[Option<(String, crate::srcmap::SrcMap)>],
        prune: (&[Option<Vec<crate::stub::StubItem>>], Option<&[(usize, usize)]>),
        i: usize,
        deps: &[usize],
        drop: Option<&bodies::BodyRecord>,
    ) -> String {
        let c = &crates[i];
        // The source: own + the dependency crates (appended after it)
        let (own, own_map) = loaded[i].as_ref().unwrap();
        let mut src = own.clone();
        let mut map = own_map.clone();
        let default_edition = self.opts.edition;
        let effective_edition = |c: &CrateSpec| c.edition.unwrap_or(default_edition);
        let edition = effective_edition(c);
        if map.macro_spans.is_none() && deps.iter().any(|&j| dep_loaded[j].as_ref().unwrap().1.macro_spans.is_some()) {
            map.macro_spans = Some(crate::macro_spans::MacroSpans::new(edition));
        }
        let track_contexts = map.macro_spans.is_some() && (expansion_contexts(own_map).is_some()
            || deps.iter().any(|&j| expansion_contexts(&dep_loaded[j].as_ref().unwrap().1).is_some()));
        let own_lines = n_lines(own) + 1;
        let mut at = own_lines + 1;
        src.push('\n');
        let no_prune = std::env::var_os("ZUSTC_NO_DEP_PRUNE").is_some();
        // (a dependency with a prepared interface (ZUSTC_RMETA) is pruned and its bodies left out as any other: its
        // kept chunks' results are those of its whole interface, which may say more than the pruned text would
        // (qualify_glob_variants: `Override::Inherit` where an enum pruning blanks shares the variant), the same
        // items written out. Not with ZUSTC_RMETA_VERIFY, which compares those results with the full preparation of
        // the same text: of the whole interface)
        let rmeta_verify = std::env::var_os("ZUSTC_RMETA_VERIFY").is_some();
        let with_rmeta: Vec<bool> = self.ws_rmeta.iter().map(Option::is_some).collect();
        let whole = |j: usize| with_rmeta.get(j).copied().unwrap_or(false) && rmeta_verify;
        let mut ranges: Vec<(u32, u32, Vec<usize>, u32)> = vec![];
        let mut dep_fps: Vec<Option<Key>> = vec![];
        let mut dep_fns: Vec<bodies::DepFns> = vec![];
        let mut bodies_dropped = 0;
        for &j in deps {
            let (t0, m) = dep_loaded[j].as_ref().unwrap();
            // (items not reachable by name are blanked out: flattening, summaries, Program and the prelude selection then get only what is used)
            let pruned;
            // (the spans of the text as it is pruned and its bodies left out: the dependency's own, read, where it is not)
            let mut spans: Option<crate::macro_spans::MacroSpans> = None;
            let mut cuts = vec![];
            let t: &str = match (prune.1, prune.0.get(j).and_then(|x| x.as_ref())) {
                (Some(reach), Some(its)) if !no_prune && !whole(j) => {
                    let mut keep = vec![false; its.len()];
                    for &(jj, k) in reach {
                        if jj == j {
                            keep[k] = true;
                        }
                    }
                    cuts = crate::stub::prune_cuts(its, &keep);
                    let (p, edits) = crate::stub::prune_edits(t0, &cuts);
                    spans = m.macro_spans.as_ref().map(|o| o.rewritten(edits));
                    pruned = p;
                    pruned.as_str()
                }
                _ => t0.as_str(),
            };
            // (the bodies the record leaves out (session/bodies.rs), each fn placed as in the whole text: its place
            // stands for the same fn whatever the reach prunes out)
            let dropped;
            let fp = (drop.is_some() && !whole(j)).then(|| bodies::text_fp(t0));
            let mut its_fns = bodies::DepFns::default();
            let t: &str = match (fp, drop) {
                (Some(fp), Some(rec)) => {
                    // (the text's fns, kept by its fingerprint: a dependency's text is the last build's)
                    let fns0 = self.kept_fn_bodies(out_dir, &crates[j].name, t0, fp);
                    let fns = crate::stub::fns_after_prune(&fns0, t0, &cuts);
                    if std::env::var_os("ZUSTC_DEP_PART_VERIFY").is_some() {
                        let read: Vec<(u32, Option<(usize, usize)>)> = crate::stub::fn_bodies(t).iter().map(|f| (f.line, f.body.map(|b| (b.0, b.1)))).collect();
                        let moved: Vec<(u32, Option<(usize, usize)>)> = fns.iter().map(|f| (f.line, f.body.map(|b| (b.0, b.1)))).collect();
                        if read != moved {
                            panic!("internal: the fns of crate `{}` placed in its whole text differ from its pruned text's", crates[j].name);
                        }
                    }
                    its_fns.present = fns.iter().map(|f| bodies::place(f.line, f.ord)).collect();
                    match rec.places(&crates[j].name, fp) {
                        Some(set) => {
                            let leave = |l: u32, o: u32| set.contains(&bodies::place(l, o));
                            // (the bodies left out, by the line their stand-in is on)
                            its_fns.dropped = fns.iter().filter_map(|f| match f.body {
                                Some((a, _, true)) if leave(f.line, f.ord) => {
                                    let nl = crate::newlines::count(&t.as_bytes()[f.at..a]) as u32;
                                    Some((f.line + nl, bodies::place(f.line, f.ord)))
                                }
                                _ => None,
                            }).collect();
                            let (out, edits) = crate::stub::drop_bodies_edits(t, &fns, &leave);
                            let n = edits.len();
                            if n > 0 && let Some(s) = spans.as_ref().or(m.macro_spans.as_ref()) {
                                let new = s.rewritten(edits);
                                spans = Some(new);
                            }
                            bodies_dropped += n;
                            dropped = out;
                            dropped.as_str()
                        }
                        None => t,
                    }
                }
                _ => t,
            };
            dep_fps.push(fp);
            dep_fns.push(its_fns);
            let f0 = map.files.len() as u32;
            for &(s, f, first) in &m.segs {
                map.segs.push((s + at - 1, f + f0, first));
            }
            map.files.extend(m.files.iter().cloned());
            if let Some(joined) = &mut map.macro_spans {
                // (a dependency whose spans are no contexts (expansion_contexts: proc-macro locations alone, for the
                // places of diagnostics, as its own build read them) is joined as one without spans, its text in the
                // root context of its edition: as when no crate of the build has contexts. Tens of thousands of
                // expansions that change nothing, else carried through the preparation and its record)
                if track_contexts {
                    joined.append(src.len(), t.len(), effective_edition(&crates[j]), expansion_contexts(m).and(spans.as_ref().or(m.macro_spans.as_ref())));
                }
                if let Some(spans) = spans.as_ref().or(m.macro_spans.as_ref()) {
                    joined.append_proc_locations(src.len(), t.len(), at - 1, spans);
                }
            }
            src.push_str(t);
            src.push('\n');
            let end = at + n_lines(t) + 1;
            ranges.push((at, end, vec![], crate_tag(&crates[j].name)));
            at = end;
        }
        if !track_contexts && map.macro_spans.as_ref().is_some_and(|spans| !spans.has_proc_locations()) {
            map.macro_spans = None;
        }
        // (the crates visible from dependency crate j: j itself and j's transitive dependencies)
        let indices = std::cell::OnceCell::new();
        for (k, &j) in deps.iter().enumerate() {
            let mut seen = vec![false; crates.len()];
            let mut st = vec![j];
            seen[j] = true;
            while let Some(x) = st.pop() {
                for d in &crates[x].deps {
                    if let Some(&y) = indices.get_or_init(|| crate_indices(crates)).get(d.as_str()) {
                        if !seen[y] {
                            seen[y] = true;
                            st.push(y);
                        }
                    }
                }
            }
            let mut vis: Vec<usize> = vec![];
            for (q, &y) in deps.iter().enumerate() {
                if seen[y] {
                    vis.push(q);
                }
            }
            ranges[k].2 = vis;
        }
        let externs = externs_of(crates, loaded, dep_loaded, i, deps, self.opts.edition);
        let dep_editions = if deps.iter().any(|&j| effective_edition(&crates[j]) != edition) {
            deps.iter().map(|&j| effective_edition(&crates[j])).collect()
        } else {
            Vec::new()
        };
        self.ctx = CrateCtx {
            edition: c.edition,
            lib: if c.lib { Some(c.name.clone()) } else { None },
            own_lines,
            map,
            deps: deps.iter().map(|&j| crates[j].name.clone()).collect(),
            externs,
            features: Some(c.features.clone()),
            cfgs: c.cfgs.clone(),
            env: c.env.clone(),
            test_harness: c.test,
            all_lints_capped: c.cap_lints && deps.iter().all(|&j| crates[j].cap_lints),
            // (only on the lines of the expanded text: an expansion keeps a call's lines)
            written: self.ws_written.get(i).cloned().flatten().filter(|w| n_lines(w) == own_lines - 1),
            editable_deps: deps.iter().enumerate().filter_map(|(k, &j)| {
                (!crates[j].shared && !crates[j].cap_lints).then_some((ranges[k].0, ranges[k].1))
            }).collect(),
            dep_ranges: ranges,
            dep_editions,
            standalone_path: false,
            dep_fps: drop.is_some().then_some(dep_fps),
            bodies_dropped,
            dep_fns,
            body_record: None,
        };
        self.sel.prep.rmeta = deps.iter().filter_map(|&j| self.ws_rmeta.get(j).cloned().flatten()).collect();
        self.sel.prep.rmeta_from = own_lines as usize;
        let expanded = |j: usize| self.ws_expanded.get(j).copied().unwrap_or(false);
        self.sel.prep.expanded = expanded(i) && deps.iter().all(|&j| expanded(j));
        src
    }

    /// Prepare interfaces in dependency order, including a single ready job: each one's interface
    /// preprocessed after its dependencies' (as a dependent's source has them, unpruned), their chunks taken from
    /// theirs, with their texts' macro spans
    fn ws_rmetas(
        &mut self, crates: &[CrateSpec], loaded: &[Option<(String, crate::srcmap::SrcMap)>], dep_loaded: &[Option<(String, crate::srcmap::SrcMap)>],
        order: &[usize], all_deps: &dyn Fn(usize) -> Vec<usize>, out_dir: &std::path::Path,
    ) -> R<()> {
        for &j in order {
            let deps = all_deps(j);
            let text_of = |k: usize| dep_loaded[k].as_ref().or(loaded[k].as_ref());
            if deps.iter().chain(std::iter::once(&j)).any(|&k| text_of(k).is_none()) {
                continue;
            }
            // (as ws_source joins them, each interface and a newline. Without its own text and the newline after it: a
            // chunk starts at a line's first token after another token only, and the first one's would take that line)
            // (and their spans, each text's own contexts and proc-macro locations, as ws_source joins those, from a root
            // that is none of theirs: what a chunk's output spans are is then told by its input's, wherever the root's
            // text is (prep::rmeta_with_spans))
            let mut src = String::new();
            let mut spans = crate::macro_spans::MacroSpans::new(0);
            let mut lines_before = 0u32;
            let mut from = 0usize;
            for &k in deps.iter().chain(std::iter::once(&j)) {
                let (t, m) = text_of(k).unwrap();
                if k == j {
                    from = n_lines(&src) as usize;
                }
                spans.append(src.len(), t.len(), crates[k].edition.unwrap_or(self.opts.edition), m.macro_spans.as_ref());
                if let Some(ms) = &m.macro_spans {
                    spans.append_proc_locations(src.len(), t.len(), lines_before, ms);
                }
                src.push_str(t);
                src.push('\n');
                lines_before += n_lines(t) + 1;
            }
            let mut names: Vec<String> = deps.iter().chain(std::iter::once(&j)).map(|&k| crates[k].name.clone()).collect();
            names.extend(externs_of(crates, loaded, dep_loaded, j, &deps, self.opts.edition));
            let c = &crates[j];
            let mut cfg = self.opts.cfg_of(&c.features, &c.cfgs, &c.env);
            cfg.edition = c.edition.unwrap_or(self.opts.edition);
            // (kept in out_dir/<name>.rmeta: the key of what it was made from, then it (prep::Rmeta::to_bytes))
            let mut h = KeyHasher::new();
            h.add(&self.cid);
            h.add("with spans");
            h.add(&spans.key());
            h.add(&src);
            h.add(&names);
            h.add(&cfg);
            h.add(&deps.iter().map(|&k| self.ws_rmeta[k].is_some()).collect::<Vec<bool>>());
            let key = h.finish().to_le_bytes();
            let path = out_dir.join(format!("{}.rmeta", c.name).as_str());
            if !self.opts.no_cache {
                if let Some(r) = std::fs::read(path.as_path()).ok().filter(|b| b.starts_with(&key)).and_then(|b| crate::prep::Rmeta::from_bytes(&b[key.len()..])) {
                    self.ws_rmeta[j] = Some(std::sync::Arc::new(r));
                    continue;
                }
            }
            let dep_rmeta: Vec<_> = deps.iter().filter_map(|&k| self.ws_rmeta[k].clone()).collect();
            self.ws_rmeta[j] = crate::prep::rmeta_with_spans(&src, &names, Some(&cfg), &dep_rmeta, from, Some(spans))?.map(std::sync::Arc::new);
            if let (false, Some(r)) = (self.opts.no_cache, &self.ws_rmeta[j]) {
                let mut b = key.to_vec();
                b.extend_from_slice(&r.to_bytes());
                let _ = crate::fsw::write(path.as_path(), b);
            }
        }
        Ok(())
    }

    /// check_workspace's crate: its errors, as `file:line:col: message` (relocated as build_one's error is: one in a
    /// dependency's lines (an instance of its generic fn, an item of its interface) at the dependency's file). An
    /// error of the analysis is the only one, as with `zustc check`; the fns' bodies are all checked, each one's
    /// errors reported
    #[cold]
    fn check_one(
        &mut self,
        crates: &[CrateSpec],
        loaded: &[Option<(String, crate::srcmap::SrcMap)>],
        dep_loaded: &[Option<(String, crate::srcmap::SrcMap)>],
        prune: (&[Option<Vec<crate::stub::StubItem>>], Option<(&[(usize, usize)], Option<&[(usize, usize)]>)>),
        i: usize,
        deps: &[usize],
        out_dir: &std::path::Path,
    ) -> Vec<String> {
        // (zago check, once per process: the marks of an earlier check too. Not for an editor, whose Session keeps them)
        let marks = (!self.opts.no_cache && !self.record_types && self.ws_only.is_none() && self.ws_overlay.is_empty()).then(|| out_dir.join(format!("{}.check-cache", crates[i].name).as_str()));
        if !self.opts.no_cache {
            self.disk = self.open_cache(out_dir.join(format!("{}.cache", crates[i].name).as_str()));
            self.disk_check = marks.clone().map(|p| self.open_cache(p)).unwrap_or_else(crate::build_cache::BuildCache::empty);
        }
        // (what its analysis reads of the last build's (spec_path below), read beside what comes before it, from the
        // caches opened above)
        // A check reaches a different set of dependency bodies. Keep its
        // prediction and associated analysis records across builds.
        let spec = marks.as_ref().map(|p| p.with_extension("check-pspec"));
        if let Some(path) = &spec {
            self.prefetch_for_analysis(path.clone());
        }
        // (the dependency bodies the crate's last build reached none of are left out, as build_one leaves them out
        // (session/bodies.rs): the check reads less. Only the record of a build, read, not written: the check compiles
        // nothing. A diagnostic not in the crate's own lines may come of a body left out (one that only an own fn the
        // build did not compile calls, a dead one): the crate is checked again with every body, whose diagnostics are
        // the check's. Not for an editor's check (marks: zago check alone))
        // (with the bodies earlier checks found they needed kept: bodies::check_keeps_path)
        let keeps_path = bodies::check_keeps_path(out_dir, &crates[i].name);
        let record = (marks.is_some() && bodies::enabled()).then(|| {
            bodies::BodyRecord::read(out_dir.join(format!("{}.bodies", crates[i].name).as_str()).as_path())
                .with_kept(&bodies::BodyRecord::read(keeps_path.as_path()))
        });
        // (the reach without the bodies left out (Reach::part) with them; the whole one without)
        let full = (prune.0, prune.1.map(|(full, _)| full));
        let part = (prune.0, prune.1.map(|(full, part)| if record.is_some() { part.unwrap_or(full) } else { full }));
        let mut src = self.ws_source(out_dir, crates, loaded, dep_loaded, part, i, deps, record.as_ref());
        // (record_types: this crate's records, not another's of the same fns' names)
        let name = &crates[i].name;
        if self.record_types {
            self.rec = self.ws_types.remove(name).unwrap_or_default();
        }
        if marks.is_some() {
            self.spec_path = spec;
            self.chk_path = (!self.opts.no_cache).then(|| out_dir.join(format!("{name}.check-record").as_str()));
        }
        let mut diags = self.check(&src);
        let own_lines = self.ctx.own_lines as usize;
        if self.ctx.bodies_dropped > 0 && diags.iter().any(|d| bodies::may_need_a_body(Some(d.line).filter(|&l| l > 0), own_lines)) {
            if std::env::var_os("ZUSTC_DROP_DEBUG").is_some() {
                eprintln!("crate `{name}`: checked again with every dependency body");
                for d in diags.iter().take(5) {
                    eprintln!("  {}", self.ctx.map.relocate_written_err(&format!("{}:{}: {}", d.line, d.col, d.msg), &src));
                }
            }
            // (the bodies left out near those diagnostics, by the left-out text's lines: kept by the next checks if the
            // check with every body does not have them (BodyRecord::needed, as a build finds them))
            let mut needed = bodies::BodyRecord::default();
            if let Some(rec) = &record {
                for d in diags.iter().filter(|d| bodies::may_need_a_body(Some(d.line).filter(|&l| l > 0), own_lines)) {
                    needed.add_keeps(&rec.needed(Some(d.line).filter(|&l| l > 0), None, &self.ctx.deps, &self.ctx.dep_ranges, &self.ctx.dep_fns));
                }
            }
            src = self.ws_source(out_dir, crates, loaded, dep_loaded, full, i, deps, None);
            diags = self.check(&src);
            let own_lines = self.ctx.own_lines as usize;
            if !self.opts.no_cache && !needed.deps.is_empty()
                && !diags.iter().any(|d| bodies::may_need_a_body(Some(d.line).filter(|&l| l > 0), own_lines))
            {
                let mut kept = bodies::BodyRecord::read(keeps_path.as_path());
                kept.add_keeps(&needed);
                kept.write(keeps_path.as_path());
            }
        }
        if !diags.is_empty() && !deps.is_empty() {
            let mut lookup = DependencyDiagnostics { crates, loaded, deps, files: HashMap::default() };
            for d in &mut diags {
                if d.line <= own_lines && let Some((col, message)) = lookup.explain(d, &src, &self.ctx.map) {
                    d.col = col;
                    d.msg = message;
                }
            }
        }
        if let Some(p) = &marks {
            let _ = self.save_check_cache(p.as_path(), !diags.is_empty());
        }
        self.disk_check = crate::build_cache::BuildCache::empty();
        // (a program's type renamed against the prelude's: its own name, as zustc shows it; in the message only, not
        // in the file's path)
        let out = diags.iter().map(|d| self.ctx.map.relocate_written_err(&format!("{}:{}: {}", d.line, d.col, d.msg.replace("__u_", "")), &src)).collect();
        // (its types at their files' places, as its errors are put)
        if self.record_types {
            let map = &self.ctx.map;
            // (by file: the parts are in the combined source's order, a file's lines together. A part is of one item,
            // in one file: placed again by its first line, its entries shared; fixed where the combined source's
            // columns differ from the file's (SrcMap::colfix), and those kept for the next check)
            let mut colfix = map.colfix.clone();
            colfix.sort_unstable();
            let fixed = &mut self.rec.fixed;
            let mut seen: FxSet<std::sync::Arc<str>> = FxSet::default();
            let mut t: Vec<(String, Vec<super::TypeSeg>)> = vec![];
            for mut s in std::mem::take(&mut self.type_table) {
                let (f, fl) = map.locate(s.start);
                let d = fl as i64 - s.start as i64;
                let (lo, hi) = (colfix.partition_point(|x| x.0 < s.start), colfix.partition_point(|x| x.0 <= s.end));
                if lo < hi {
                    let fixes: Vec<(u32, u32, i32)> = colfix[lo..hi].iter().map(|&(l, c, cum)| (l - s.start, c, cum)).collect();
                    seen.insert(s.root.clone());
                    let hit = fixed.get(&s.root).filter(|e| std::sync::Arc::ptr_eq(&e.0, &s.ents) && e.1 == fixes).map(|e| e.2.clone());
                    s.ents = match hit {
                        Some(e) => e,
                        None => {
                            let (off, start) = (s.off, s.start);
                            // (SrcMap::fix_col on the part's lines' fixes only)
                            let col_of = |line: u32, col: u32| -> u32 {
                                let mut sh = 0;
                                for &(l, c, cum) in &fixes {
                                    if l + start == line && c <= col {
                                        sh = cum;
                                    }
                                }
                                (col as i64 - sh as i64).max(0) as u32
                            };
                            // (the combined source's column of an entry of the item's first line counts from the
                            // line's start; kept from the item's start, as TypeSeg's are)
                            let c0 = s.col0;
                            let e: std::sync::Arc<Vec<(u32, u32, std::sync::Arc<str>)>> = std::sync::Arc::new(
                                s.ents
                                    .iter()
                                    .map(|(l, c, ty)| {
                                        let sh = if *l == 1 { c0 } else { 0 };
                                        (*l, col_of((*l as i64 + off) as u32, c + sh + 1).saturating_sub(1 + sh), ty.clone())
                                    })
                                    .collect(),
                            );
                            fixed.insert(s.root.clone(), (s.ents.clone(), fixes, e.clone()));
                            e
                        }
                    };
                }
                s.off += d;
                s.start = (s.start as i64 + d) as u32;
                s.end = (s.end as i64 + d) as u32;
                match t.last_mut() {
                    Some((g, v)) if g == f => v.push(s),
                    _ => t.push((f.to_string(), vec![s])),
                }
            }
            fixed.retain(|r, _| seen.contains(r));
            self.ws_table.push((name.clone(), t));
            let rec = std::mem::take(&mut self.rec);
            self.ws_types.insert(name.clone(), rec);
        }
        self.drop_ctx();
        self.finish_writes();
        out
    }

    /// Compiles the single workspace crate i and writes the .o, the cache and the fingerprint. (result, whether the .o changed, time (ns))
    fn build_one(
        &mut self,
        crates: &[CrateSpec],
        loaded: &[Option<(String, crate::srcmap::SrcMap)>],
        dep_loaded: &[Option<(String, crate::srcmap::SrcMap)>],
        prune: (&[Option<Vec<crate::stub::StubItem>>], Option<(&[(usize, usize)], Option<&[(usize, usize)]>)>),
        i: usize,
        deps: &[usize],
        message_input: Option<&str>,
        fp: &str,
        out_dir: &std::path::Path,
    ) -> R<(BuildReport, bool, u64)> {
        let c = &crates[i];
        let t1 = now_ns();
        let fp_path = out_dir.join(format!("{}.fp", c.name).as_str());
        let op = out_dir.join(format!("{}.o", c.name).as_str());
        let cp = out_dir.join(format!("{}.cache", c.name).as_str());
        // An immutable registry library with no editable dependencies is
        // reused as a whole object. Keep its normal fingerprints, dependency
        // interface and analysis cache. An attached proc macro contributes
        // its expansion here, not an editable Rust body.
        let whole_object = !self.opts.no_cache && c.shared && c.lib && !c.test
            && deps.iter().all(|&j| crates[j].shared || crates[j].proc_macro.is_some());
        let cache_edits = !self.opts.no_cache && !whole_object;
        let mut r = BuildReport::default();
        // (the dependency bodies the last build reached none of are left out (session/bodies.rs). If one was needed,
        // or an error is not in the crate's own lines, the crate is built again with every body: an error comes from
        // that build. One in its own lines is the crate's, shown at once (bodies::may_need_a_body))
        let bp = out_dir.join(format!("{}.bodies", c.name).as_str());
        // A stable layout never drops a body. Skip tracking their
        // positions and reachability as well as reading the record.
        let record = (!self.opts.no_cache && bodies::enabled() && !stable_binary(c, deps, &self.opts))
            .then(|| bodies::BodyRecord::read(bp.as_path()));
        let all = bodies::BodyRecord::default();
        let mut needed = bodies::BodyRecord::default();
        // When omitting bodies also removes whole dependency items,
        // switching to the smaller reach after a full build renumbers the
        // remaining items and invalidates cached callers throughout the
        // binary. Keep the full layout if the smaller reach would still
        // include at least half the items. Omit unused bodies as usual
        // when it preserves the item set or most items can be discarded.
        let keep_layout = !c.lib && record.is_some() && matches!(prune.1, Some((full, Some(part)))
            if part.len() < full.len() && full.len() - part.len() <= part.len());
        let mut drop = if keep_layout { Some(&all) } else { record.as_ref() };
        // (what its analysis reads of the last build's (spec_path below), read beside what comes before it, from the
        // cache opened above)
        let diag_path = (!self.opts.no_cache && !c.shared && !c.test && !c.lib
            && std::env::var_os("ZUSTC_NO_LITERAL_DIAGNOSTICS").is_none())
            .then(|| out_dir.join(format!("{}.build-error", c.name)));
        let mut diag = diag_path.as_deref().and_then(failed_literal::Previous::read);
        let mut verify = None;
        let workspace = !self.opts.opt && stable_binary(c, deps, &self.opts) && !self.opts.test && !c.cap_lints && diag.is_none()
            && std::env::var_os("ZUSTC_NO_STAMP").is_none()
            && std::env::var_os("ZUSTC_NO_PROG_CACHE").is_none()
            && std::env::var_os("ZUSTC_NO_WORKSPACE_IMAGE").is_none();
        let path = op.with_extension("wimage");
        let mut pending = image::Pending::default();
        // A workspace image contains its own analysis and machine code.
        // Avoid opening the normal caches unless the image misses.
        if !workspace && !self.opts.no_cache {
            self.disk = crate::build_cache::BuildCache::open(cp.as_path());
            if cache_edits && diag.is_none() {
                self.prefetch_for_analysis(out_dir.join(format!("{}.pspec", c.name).as_str()));
            }
        }
        let mut key = 0;
        let (a, obj) = loop {
            // (the reach without the bodies left out (Reach::part) with them; the whole one with every body)
            let reach = prune.1.map(|(full, part)| if drop.is_some_and(|d| std::ptr::eq(d, &all)) || record.is_none() { full } else { part.unwrap_or(full) });
            let src = self.ws_source(out_dir, crates, loaded, dep_loaded, (prune.0, reach), i, deps, drop);
            if workspace {
                key = image::workspace_key(self, c);
                if let Some(rebuilt) = image::object_at(self, &src, &path, key, true) {
                    let obj = rebuilt.bytes;
                    if let Some((table, gap)) = rebuilt.docs && let Some((own, own_map)) = &loaded[i] {
                        docs::save_at(&op, own, own_map, &obj, table, Some(gap));
                    }
                    replace_workspace_object(&op, &obj)?;
                    crate::fsw::write(&fp_path, fp).map_err(|e| format!("{}: {e}", fp_path.display()))?;
                    self.drop_ctx();
                    self.finish_writes();
                    r.object_bytes = obj.len();
                    r.fns_compiled = rebuilt.compiled;
                    r.fns_hit = rebuilt.hits;
                    r.items_parsed = 1;
                    if self.opts.time { eprintln!("  {:<12} recompiled edited function from workspace image", c.name); }
                    return Ok((r, true, now_ns() - t1));
                }
                self.disk = crate::build_cache::BuildCache::open(cp.as_path());
                self.prefetch_for_analysis(out_dir.join(format!("{}.pspec", c.name).as_str()));
            }
            if let Some(prior) = diag.take() {
                if let Some(error) = prior.error(&c.name, self, &src) {
                    if self.opts.time { eprintln!("  {:<12} reused literal type mismatch", c.name); }
                    if std::env::var_os("ZUSTC_LITERAL_DIAGNOSTICS_VERIFY").is_none() {
                        return Err(error);
                    }
                    verify = Some(error);
                }
                self.prefetch_for_analysis(out_dir.join(format!("{}.pspec", c.name).as_str()));
            }
            let dropped = self.ctx.bodies_dropped;
            // (an error: at the combined source's line, and as it is shown)
            let res = (|| {
                self.spec_path = cache_edits.then(|| out_dir.join(format!("{}.pspec", c.name).as_str()));
                // (the codegen runs beside the full preparation that verifies a predicted one (analyze_then): of the
                // analysis done again too, with the counts as they were before it)
                let counts = (r.fns_hit, r.fns_compiled);
                if whole_object {
                    // Keep the same split by dependency as a workspace analysis
                    // with a preparation record, without serializing the parts.
                    self.sel.deps = Default::default();
                    self.sel.deps.compiler = self.cid;
                    self.sel.deps.on = true;
                }
                let (a, obj) = self.analyze_then(&src, |s, a| {
                    (r.fns_hit, r.fns_compiled) = counts;
                    // Siblings still use the machine code in memory, even on
                    // a clean build. Only persist entries used by analysis
                    // for immutable libraries so a later check can read them.
                    let analysis_keys = whole_object.then(|| std::mem::take(&mut s.used));
                    let obj = s.compile_object(a, &src, &mut r, None, workspace.then_some(&mut pending));
                    if let Some(keys) = analysis_keys {
                        s.used = keys;
                    }
                    obj
                });
                if whole_object {
                    self.sel.deps = Default::default();
                }
                let a = a.map_err(|e| {
                    let e = self.unhoist_analysis_err(&src, e);
                    ((bodies::err_line(&e), None), format!("crate `{}`: {}", c.name, self.ctx.map.relocate_expanded_err(&e, &src)))
                })?;
                // (an error of the codegen: at the place of the prepared source a body left out is at, if it is at one.
                // The analysis is freed aside then too: a type error in a body is found here)
                match obj.expect("analyze_then runs the codegen of an analysis") {
                    Ok(obj) => Ok((a, obj)),
                    Err(e) => {
                        let e = build_const_err(e, &src, &a);
                        let nth = bodies::err_at(&e).and_then(|(l, col)| bodies::dropped_at(&a.src, l, col));
                        self.drop_later(a);
                        Err(((bodies::err_line(&e), nth), format!("crate `{}`: {}", c.name, self.ctx.map.relocate_expanded_err(&e, &src))))
                    }
                }
            })();
            if let Some(expected) = verify.take() {
                assert_eq!(res.as_ref().err().map(|(_, e)| e), Some(&expected), "internal: cached type mismatch differs from a new build");
            }
            match res {
                Ok(x) => {
                    r.bodies_dropped = dropped;
                    break x;
                }
                Err(((line, nth), e)) if dropped > 0 && bodies::may_need_a_body(line, self.ctx.own_lines as usize) => {
                    if std::env::var_os("ZUSTC_DROP_DEBUG").is_some() {
                        eprintln!("crate `{}`: built again with every dependency body: {e}", c.name);
                    }
                    if let Some(rec) = &record {
                        needed = rec.needed(line, nth, &self.ctx.deps, &self.ctx.dep_ranges, &self.ctx.dep_fns);
                    }
                    r = BuildReport { bodies_retried: true, ..BuildReport::default() };
                    drop = Some(&all);
                }
                Err(((line, _), e)) => {
                    if let (Some(path), Some(line)) = (&diag_path, line) {
                        failed_literal::write(path, &c.name, self, &src, line, &e);
                    }
                    // (what it compiled, with what the last build kept: the edit that fixes the error, and the next
                    // build of the same error, read them)
                    if !self.opts.no_cache {
                        self.save_cache_failed(cp.as_path());
                    }
                    return Err(e);
                }
            }
        };
        if workspace { pending.write_at(path, key, &op, Some(self)); }
        self.save_blanket_scopes(&a);
        r.items_parsed = a.n_parsed;
        if !self.opts.no_cache && !self.opts.opt && !c.lib && !c.shared && !c.test && !self.opts.test && let Some(&table) = a.doc_table.get()
            && let Some((own, own_map)) = &loaded[i] {
            docs::save(&op, own, own_map, &obj, table);
        }
        if !self.opts.no_cache && !a.inl.messages.is_empty() {
            let slots = a.inl.message_offsets.lock().unwrap();
            let own = &loaded[i].as_ref().unwrap().0;
            if self.opts.opt {
                messages::save_formats(&op, fp, own, &a.inl.messages, &slots, &obj);
            } else {
                messages::save(&op, fp, own, message_input, &slots, &obj);
            }
        }
        self.drop_later(a);
        r.object_bytes = obj.len();
        if !self.opts.no_cache {
            self.save_cache_keep(cp.as_path())?;
            if let (Some(mut rec), Some(old)) = (self.ctx.body_record.take(), &record) {
                rec.settle(old, &needed);
                rec.write(bp.as_path());
            }
        } else {
            // (the fingerprints of an earlier cached build no longer describe the object written here: without them the
            // next cached build compiles and links again)
            let _ = std::fs::remove_file(fp_path.as_path());
            let _ = std::fs::remove_file(out_dir.join(format!("{}.fp2", c.name).as_str()));
        }
        let changed = !std::fs::read(&op).is_ok_and(|old| old == obj);
        if changed {
            replace_workspace_object(&op, &obj)?;
        }
        if !self.opts.no_cache {
            crate::fsw::write(&fp_path, fp).map_err(|e| format!("{}: {e}", fp_path.display()))?;
        }
        self.drop_ctx();
        self.finish_writes();
        Ok((r, changed, now_ns() - t1))
    }

    /// The precise fingerprint (build_workspace's .fp2): the hash of the compiler, the settings, own source (after expansion), the names and
    /// files of the dependency crates, and the items of the dependency crates' interfaces reachable by name from own identifiers
    /// (reached: with their hashes, Reach::full)
    #[allow(clippy::too_many_arguments)]
    fn precise_fp(
        &self,
        c: &CrateSpec,
        own: &str,
        own_map: &crate::srcmap::SrcMap,
        deps: &[usize],
        crates: &[CrateSpec],
        loaded: &[Option<(String, crate::srcmap::SrcMap)>],
        prepared: &[Option<(String, crate::srcmap::SrcMap)>],
        reached: &[(usize, usize, Key)],
        paths: bool,
        out_dir: &str,
    ) -> String {
        let mut h = KeyHasher::new();
        h.add(&self.cid);
        h.add(&(self.opts.opt as u8));
        // (the backend: a wasm32 crate's object is its module parts, an x86-64 one an ELF object)
        h.add(&self.opts.backend_id());
        h.add(&(c.lib as u8));
        h.add(&c.name);
        add_crate_cfg(&mut h, c, &self.opts, paths);
        h.add(own);
        if !own_map.crate_aliases.is_empty() {
            h.add(&own_map.crate_aliases);
        }
        // (as in the .fp: the locations after an `include!` follow the included code's lines)
        if !own_map.included_code.is_empty() {
            h.add(&own_map.segs);
        }
        if let Some(spans) = expansion_contexts(own_map) {
            h.add(spans);
        }
        for f in &own_map.files {
            h.add(portable_display(f, out_dir));
        }
        for &j in deps {
            h.add(&crates[j].name);
            // (the names it gives its dependencies: a path in its generic code, which this crate compiles, means
            // another crate when they change, the text the same)
            h.add(&crates[j].aliases);
            h.add(&crates[j].edition.unwrap_or(self.opts.edition));
            let map = &prepared[j].as_ref().unwrap().1;
            if !map.crate_aliases.is_empty() {
                h.add(&map.crate_aliases);
            }
            if let Some(spans) = expansion_contexts(map) {
                h.add(spans);
            }
            for f in &loaded[j].as_ref().unwrap().1.files {
                h.add(portable_display(f, out_dir));
            }
        }
        // (each item reached by its crate's place among deps, whose names come above, and its hash: hashed at once)
        let mut at = vec![u32::MAX; crates.len()];
        for (n, &j) in deps.iter().enumerate() {
            at[j] = n as u32;
        }
        let mut all: Vec<u8> = Vec::with_capacity(reached.len() * 20);
        for &(j, _, hash) in reached {
            all.extend_from_slice(&at[j].to_le_bytes());
            // (one of no dep's: by its name)
            if at[j] == u32::MAX {
                all.extend_from_slice(crates[j].name.as_bytes());
                all.push(0xff);
            }
            all.extend_from_slice(&hash.to_le_bytes());
        }
        h.add(&all[..]);
        key_hex(h.finish())
    }

    /// Build the workspace while warming a separate library cache. The
    /// caller holds the profile lock and later builds the complete graph
    /// normally, including validation and diagnostics for those libraries.
    /// Only the main workspace's result is authoritative.
    pub fn build_workspace_with_seed(
        &mut self, crates: &[CrateSpec], out_dir: &std::path::Path,
        failed: Option<&mut Option<WorkspaceInputs>>,
        options: Options, libraries: &[CrateSpec], seed_dir: &std::path::Path,
    ) -> R<WsReport> {
        if !single_threaded() {
            return self.build_workspace_tracking_errors(crates, out_dir, failed);
        }
        let pid = fork_counted();
        if pid == 0 {
            let _exit = ChildExit;
            let mut seed = Session::new(options);
            let result = seed.build_workspace(libraries, seed_dir);
            seed.finish();
            // Even a successful build can lack a stamp if a source file
            // appears newer than the start of the build. Keep the completed
            // libraries available for individual fingerprint checks.
            if result.is_ok() && !seed_dir.join(WS_STAMP).is_file() {
                let _ = std::fs::write(seed_dir.join(WS_SEED), []);
            }
            // SAFETY: as in build_workspace's own workers, do not run
            // destructors for the calling process or release its locks.
            unsafe { c_exit(if result.is_ok() { 0 } else { 1 }) }
        }
        // Also join the child on error or unwind, before releasing the
        // profile lock. If fork failed the ordinary build does all the work.
        let seed = WorkspaceSeed { pid, jobs: options.jobs };
        self.build_workspace_tracking_seed(crates, out_dir, failed, Some(seed))
    }

    /// Builds a workspace: makes a .o per crate in out_dir (not written if unchanged),
    /// and for each bin links its own .o and its dependency crates' .o. They share this Session's cache
    pub fn build_workspace(&mut self, crates: &[CrateSpec], out_dir: &std::path::Path) -> R<WsReport> {
        self.build_workspace_tracking_errors(crates, out_dir, None)
    }

    /// A host worker may fall back to another compiler after a crate
    /// fails. In that case the caller can reuse the fallback decision
    /// while the inputs to the failed compilation are unchanged.
    pub fn build_workspace_tracking_errors(
        &mut self, crates: &[CrateSpec], out_dir: &std::path::Path, failed: Option<&mut Option<WorkspaceInputs>>,
    ) -> R<WsReport> {
        self.build_workspace_tracking_seed(crates, out_dir, failed, None)
    }

    fn build_workspace_tracking_seed(
        &mut self, crates: &[CrateSpec], out_dir: &std::path::Path,
        mut failed: Option<&mut Option<WorkspaceInputs>>, seed: Option<WorkspaceSeed>,
    ) -> R<WsReport> {
        if let Some(out) = failed.as_deref_mut() { *out = None; }
        // (wasm32: a crate's object is the parts of the module (write_parts); a bin's "link" writes the module from its
        // parts and its dependencies' with the module writer itself)
        let module_writer = self.opts.module_writer;
        if module_writer.is_some() {
            self.opts.module_writer = Some(write_parts);
        }
        let previous_ctx = std::mem::take(&mut self.ctx);
        let r = self.build_workspace_in(crates, out_dir, module_writer, failed, seed);
        self.opts.module_writer = module_writer;
        // (the crate's context a failed build left: freed aside, or by the exit (drop_later), not before its error is
        // shown)
        let ctx = std::mem::replace(&mut self.ctx, previous_ctx);
        if !ctx.holds_little() {
            self.drop_later(ctx);
        }
        r
    }

    /// Checks a workspace (`zago check`): every crate, in dependency order, as build_workspace prepares it, and
    /// each one's errors instead of its object (Session::check). A crate's errors do not stop the others: a crate
    /// uses its dependencies' sources, not their objects. A crate whose source cannot be read or expanded has that
    /// error, and the crates that use it are not checked (they have no interface of it to use). `failed`: the crates
    /// the caller already found so, with their errors (zago's plan). Writes no objects nor fingerprints
    pub fn check_workspace(&mut self, crates: &[CrateSpec], out_dir: &std::path::Path, failed: Vec<(String, String)>) -> R<Vec<CrateCheck>> {
        self.check_workspace_with(crates, out_dir, failed, None, &[])
    }

    /// [`Session::check_workspace`] for an editor (zust-analyzer): only the crates named in `only` are checked and
    /// reported (when given); the others are read for the interfaces those use. `overlay` (path, text) is read in place
    /// of those files: documents not saved yet. In one Session kept between calls, an unchanged crate's functions are
    /// not checked again (the in-memory cache)
    pub fn check_workspace_with(&mut self, crates: &[CrateSpec], out_dir: &std::path::Path, failed: Vec<(String, String)>, only: Option<&[String]>, overlay: &[(std::path::PathBuf, String)]) -> R<Vec<CrateCheck>> {
        self.ws_diags = Some(failed.into_iter().map(|(name, e)| CrateCheck { name, errors: vec![e], blocked_by: None }).collect());
        self.ws_only = only.map(|v| v.to_vec());
        self.ws_overlay = overlay.to_vec();
        self.ws_table.clear();
        let r = self.build_workspace(crates, out_dir);
        self.ws_only = None;
        self.ws_overlay = vec![];
        let d = self.ws_diags.take().unwrap_or_default();
        r.map(|_| d)
    }

    /// (record_types) The types the last check_workspace_with gave the checked crates' expressions: by crate, by file
    /// as its errors name it, (line, column from 0, type)
    pub fn take_ws_types(&mut self) -> Vec<(String, Vec<(String, Vec<super::TypeSeg>)>)> {
        std::mem::take(&mut self.ws_table)
    }

    fn build_workspace_in(
        &mut self, crates: &[CrateSpec], out_dir: &std::path::Path, module_writer: Option<ModuleWriter>,
        failure_inputs: Option<&mut Option<WorkspaceInputs>>, mut seed: Option<WorkspaceSeed>,
    ) -> R<WsReport> {
        let t0 = now_ns();
        // (a test crate is configured with `test`: in its fingerprint too)
        let with_test: Vec<CrateSpec>;
        let crates = if crates.iter().any(|c| c.test && !c.cfgs.iter().any(|x| x.0 == "test" && x.1.is_none())) {
            with_test = crates
                .iter()
                .map(|c| {
                    let mut c = c.clone();
                    if c.test {
                        c.cfgs.push(("test".to_string(), None));
                    }
                    c
                })
                .collect();
            &with_test[..]
        } else {
            crates
        };
        let indices = crate_indices(crates);
        let order = topo(crates, &indices)?;
        mkdir_all(out_dir)?;
        // (a check (check_workspace): a crate whose source cannot be read, or expanded, has that error, and the
        // crates that use it are not checked; the others are)
        let checking = self.ws_diags.is_some();
        // (a no-op build: if nothing the last build read changed, every crate is fresh, and no text is loaded. Only
        // after a build that ended well, and not for a check or an editor's unsaved texts)
        let wasm = module_writer.is_some();
        let stamped = !self.opts.no_cache && !checking && self.ws_only.is_none() && self.ws_overlay.is_empty();
        let checked_before = checking && !self.opts.no_cache && !self.record_types && self.ws_only.is_none() && self.ws_overlay.is_empty();
        if checked_before && !wasm && self.ws_diags.as_ref().is_some_and(Vec::is_empty)
            && let Some(checks) = self.checked_workspace(crates, &order, out_dir)
        {
            self.ws_diags = Some(checks);
            return Ok(WsReport::default());
        }
        // Only write the extra keys for workspaces with an existing check.
        let keep_check_inputs = stamped && !wasm && !self.record_types && order.first().is_some_and(|&i|
            out_dir.join(format!("{}.chk", crates[i].name)).is_file());
        let mut check_fps = keep_check_inputs.then(|| vec![String::new(); crates.len()]);
        // (transitive dependencies: in dependency order)
        // Do no work on stamp hits. Bound the index to 2 MiB and retain
        // the linear-space walk for very large workspaces.
        let reach = std::cell::OnceCell::new();
        let all_deps = |i: usize| -> Vec<usize> {
            match crates[i].deps.as_slice() {
                [] => return Vec::new(),
                // A single edge to a leaf is already in topological order.
                // In particular, a library and its binary need no index.
                [d] => {
                    let j = indices[d.as_str()];
                    if crates[j].deps.is_empty() {
                        return vec![j];
                    }
                }
                _ => {}
            }
            if crates.len() <= 4096 {
                return reach.get_or_init(|| WorkspaceReach::new(crates, &indices, &order)).ordered(i, &order);
            }
            let mut seen = vec![false; crates.len()];
            let mut st: Vec<usize> = vec![i];
            while let Some(k) = st.pop() {
                for d in &crates[k].deps {
                    if let Some(&j) = indices.get(d.as_str()) {
                        if !seen[j] {
                            seen[j] = true;
                            st.push(j);
                        }
                    }
                }
            }
            order.iter().copied().filter(|&j| seen[j]).collect()
        };
        if stamped {
            let loaded_at = std::time::SystemTime::now();
            let stamp = out_dir.join(WS_STAMP);
            let kept = WorkspaceInputs::read_stamp(&stamp).and_then(|(prior, inputs)| {
                let separate = if prior.len() == 64 { Some(self.message_root(crates, &order, wasm)?) } else { None };
                let now = self.ws_stamp_key(crates, &order, out_dir, wasm, &inputs, separate)?;
                Some((prior, now, separate, inputs))
            });
            if kept.as_ref().is_some_and(|(prior, now, ..)| prior == now) {
                let mut rep = WsReport { from_stamp: true, ..WsReport::default() };
                for &i in &order {
                    if self.opts.time {
                        eprintln!("  {:<12} fresh", crates[i].name);
                    }
                    rep.crates.push((crates[i].name.clone(), BuildReport::default()));
                }
                if self.opts.time {
                    eprintln!("  {:<12} {:>8.2} ms", "total", (now_ns() - t0) as f64 / 1e6);
                }
                return Ok(rep);
            }
            // (not kept while this build runs: a build that stops leaves none)
            let _ = std::fs::remove_file(&stamp);
            if let Some((prior, now, Some(i), inputs)) = kept
                && prior.starts_with(&now[..32])
                && self.message_edit(&crates[i], out_dir).is_some()
            {
                let mut changed = vec![false; crates.len()];
                changed[i] = true;
                let mut rep = WsReport { objects_written: 1, ..WsReport::default() };
                for &j in &order {
                    rep.crates.push((crates[j].name.clone(), BuildReport::default()));
                }
                if self.opts.time { eprintln!("  {:<12} updated message data before expansion (workspace stamp)", crates[i].name); }
                self.link_workspace(crates, &order, out_dir, module_writer, &changed, &all_deps, &mut rep)?;
                if inputs.unchanged_since(loaded_at, &[])
                    && let Some(key) = self.ws_stamp_key(crates, &order, out_dir, wasm, &inputs, Some(i))
                {
                    inputs.write_stamp(&stamp, key);
                }
                return Ok(rep);
            }
        }
        let mut prep_err: Vec<Option<String>> = vec![None; crates.len()];
        // (the crates check_workspace was given as failed)
        for c in self.ws_diags.as_mut().map(std::mem::take).unwrap_or_default() {
            if let Some(i) = crates.iter().position(|x| x.name == c.name) {
                prep_err[i] = c.errors.into_iter().next();
            }
        }
        // (the sources of the crates read: name → (the text made into `pub mod name { .. }`, the file map))
        let mut loaded: Vec<Option<(String, crate::srcmap::SrcMap)>> = vec![None; crates.len()];
        let loaded_at = std::time::SystemTime::now();
        // (the variables a crate's cached loading read, as they are now: the stamp covers them as the loading's)
        let mut cached_env: Vec<(String, Option<String>)> = vec![];
        // (each crate's configuration and where its loading is kept)
        // Older workspace files have no edition metadata and historically skipped the loader's token checks.
        let cfgs: Vec<crate::cfg::CfgSet> = crates.iter().map(|c| crate::cfg::CfgSet { edition: c.edition.unwrap_or(0), ..workspace_cfg(&self.opts, c) }).collect();
        let caches: Vec<Option<std::path::PathBuf>> = crates.iter()
            .map(|c| (!self.opts.no_cache && self.ws_overlay.is_empty()).then(|| out_dir.join(format!("{}.load", c.name).as_str())))
            .collect();
        // (the kept loadings read beside each other, a few crates to a thread by their files' sizes: a dependency's are
        // megabytes, read, decoded and checked against its files' stamps. Those not kept are loaded below)
        let mut kept: Vec<Option<Option<(String, crate::srcmap::SrcMap, Vec<(String, Option<String>)>)>>> = vec![None; crates.len()];
        // (the facts of each text as it is loaded (not a test's, which gets a harness): kept with its loading, or made when
        // it is loaded)
        let mut kept_facts: Vec<Option<TextFacts>> = vec![None; crates.len()];
        if !cfg!(target_arch = "wasm32") && caches.iter().filter(|p| p.is_some()).count() > 1 {
            let size = |i: usize| caches[i].as_ref().and_then(|p| std::fs::metadata(p.as_path()).ok()).map_or(0, |m| m.len());
            let mut by_size: Vec<(u64, usize)> = (0..crates.len()).filter(|&i| caches[i].is_some()).map(|i| (size(i), i)).collect();
            by_size.sort_unstable_by(|a, b| b.cmp(a));
            let n = self.opts.jobs.clamp(1, 4).min(by_size.len());
            // (the largest first, each to the thread with the least so far)
            let mut parts: Vec<(u64, Vec<usize>)> = vec![(0, vec![]); n];
            for (sz, i) in by_size {
                let p = parts.iter_mut().min_by_key(|p| p.0).unwrap();
                p.0 += sz;
                p.1.push(i);
            }
            let cid = self.cid;
            let (cfgs, caches) = (&cfgs, &caches);
            let got: Vec<Vec<(usize, Option<_>, Option<TextFacts>)>> = std::thread::scope(|sc| {
                let hs: Vec<_> = parts.into_iter().map(|(_, is)| sc.spawn(move || {
                    is.into_iter().map(|i| {
                        let c = &crates[i];
                        let wrap = (c.lib && !c.test).then_some(c.name.as_str());
                        let x = caches[i].as_ref().and_then(|p| cached_load(cid, p.as_path(), c, &cfgs[i], wrap));
                        let facts = x.as_ref().and_then(|x| x.3).filter(|_| !c.test);
                        (i, x.map(|(t, m, e, _)| (t, m, e)), facts)
                    }).collect()
                })).collect();
                hs.into_iter().map(|h| h.join().unwrap_or_default()).collect()
            });
            for (i, x, facts) in got.into_iter().flatten() {
                kept[i] = Some(x);
                kept_facts[i] = facts;
            }
        }
        let (load, mut env_reads) = crate::cfg::recording_env_reads(|| -> R<()> {
        for &i in &order {
            let c = &crates[i];
            let cfg = &cfgs[i];
            let cache = &caches[i];
            let wrap = (c.lib && !c.test).then_some(c.name.as_str());
            let hit = match kept[i].take() {
                Some(x) => x,
                None => {
                    let x = cache.as_ref().and_then(|p| cached_load(self.cid, p.as_path(), c, cfg, wrap));
                    kept_facts[i] = x.as_ref().and_then(|x| x.3).filter(|_| !c.test);
                    x.map(|(t, m, e, _)| (t, m, e))
                }
            };
            if let Some((text, map, env)) = hit {
                cached_env.extend(env);
                let text = if c.test { with_harness(&text, &c.display, &cfg) } else { text };
                let text = if c.lib && c.test { format!("pub mod {} {{ {text}\n}}\n", c.name) } else { text };
                loaded[i] = Some((text, map));
                continue;
            }
            kept_facts[i] = None;
            let (got, env) = crate::cfg::recording_env_reads(|| crate::srcmap::load_crate_overlay(c.root.as_path(), &c.display, &cfg, &self.ws_overlay));
            let (text, map) = match got {
                Ok(v) => v,
                Err(e) if checking => {
                    prep_err[i].get_or_insert(e);
                    Default::default()
                }
                Err(e) => return Err(e),
            };
            // Check extern bindings before wrapping the root or caching the
            // load. Configuration erases even the names of unaliased crates.
            let edition = c.edition.unwrap_or(self.opts.edition);
            if map.inputs.len() == 1 && let Some(error) = (!map.externs.is_empty())
                .then(|| super::duplicate_name(&text, None, &map.externs, edition < 2018, &mut None)).flatten()
                .or_else(|| if edition < 2018 { legacy_import_error(&text, &map, c) } else { None })
                .or_else(|| {
                    if c.cap_lints { return None }
                    if unused_extern_crates::needed(&text, &map.externs)
                        && let Some(error) = unused_extern_crates::check_declarations(&text, &map.externs, edition, true)
                    {
                        return Some(error);
                    }
                    unused_dependency(&text, &map, c)
                })
            {
                let error = map.relocate_err(&error);
                if !checking {
                    return Err(error);
                }
                prep_err[i].get_or_insert(error);
                loaded[i] = Some((text, map));
                continue;
            }
            // (the facts of the text as it is loaded, kept with it: not a test's, which gets a harness)
            let wrapped = (c.lib && !c.test).then(|| format!("pub mod {} {{ {text}\n}}\n", c.name));
            kept_facts[i] = (!c.test).then(|| TextFacts::of(wrapped.as_deref().unwrap_or(&text)));
            if let Some(p) = &cache {
                self.write_load_cache(p, c, &cfg, &text, &map, env, loaded_at, kept_facts[i]);
            }
            let text = match wrapped {
                Some(w) => w,
                None => {
                    let text = if c.test { with_harness(&text, &c.display, &cfg) } else { text };
                    if c.lib { format!("pub mod {} {{ {text}\n}}\n", c.name) } else { text }
                }
            };
            loaded[i] = Some((text, map));
        }
        Ok(())
        });
        load?;
        if self.opts.time {
            eprintln!("  {:<12} {:>8.2} ms", "(load)", (now_ns() - t0) as f64 / 1e6);
        }
        env_reads.extend(cached_env);
        let mut rep = WsReport::default();
        let mut changed = vec![false; crates.len()];
        // (the hash of the parts of a library that affect its users)
        // (if the source is the same as last time, read last time's from out_dir/<name>.iface: `source-hash interface-hash`)
        let mut ifaces: Vec<Key> = vec![0; crates.len()];
        // (each loaded text's key, once: the interface's key and the fingerprint read it, and the texts are megabytes)
        let t_keys = now_ns();
        if std::env::var_os("ZUSTC_DEP_PART_VERIFY").is_some() {
            for (l, f) in loaded.iter().zip(&kept_facts) {
                if let (Some((t, _)), Some(f)) = (l, f) {
                    assert_eq!(*f, TextFacts::of(t), "internal: the kept facts of a loaded text differ from its own");
                }
            }
        }
        let text_keys: Vec<Key> = loaded.iter().zip(&kept_facts)
            .map(|(l, f)| f.map_or_else(|| l.as_ref().map_or(0, |(t, _)| crate::key::text_key(t.as_bytes())), |f| f.key))
            .collect();
        if self.opts.time {
            eprintln!("  {:<12} {:>8.2} ms", "(text keys)", (now_ns() - t_keys) as f64 / 1e6);
        }
        for i in 0..crates.len() {
            if !crates[i].lib {
                continue;
            }
            let text = &loaded[i].as_ref().unwrap().0;
            let mut h = KeyHasher::new();
            h.add(&self.cid);
            h.add("text key");
            h.add(&text_keys[i]);
            let raw = key_hex(h.finish());
            let ip = out_dir.join(format!("{}.iface", crates[i].name).as_str());
            let old = std::fs::read_to_string(ip.as_path()).unwrap_or_default();
            let hit = match old.split_once(' ') {
                Some((r, v)) if r == raw && v.len() == 32 => parse_hex(v),
                _ => None,
            };
            ifaces[i] = match hit {
                Some(v) => v,
                None => {
                    let v = interface_hash(text);
                    let _ = crate::fsw::write(ip.as_path(), format!("{raw} {}", key_hex(v)));
                    v
                }
            };
        }
        // (whether a crate or a dependency of it names a path of the project in its environment: add_crate_cfg)
        // (only for a crate that has such a variable: the texts are searched once each, when asked)
        let mut names_paths: Vec<Option<bool>> = kept_facts.iter().map(|f| f.map(|f| f.path_env)).collect();
        let mut paths: Vec<bool> = vec![false; crates.len()];
        for i in 0..crates.len() {
            if crates[i].env.iter().any(|(k, _)| PATH_ENV.contains(&k.as_str())) {
                paths[i] = std::iter::once(i).chain(all_deps(i)).any(|j| *names_paths[j].get_or_insert_with(|| loaded[j].as_ref().is_some_and(|l| names_path_env(&l.0))));
            }
        }
        let output_root = self.opts.workspace_output_root.clone();
        let out_s = output_root.as_deref().unwrap_or(out_dir).to_str().unwrap_or("");
        // (each crate's features, cfgs and environment: add_crate_cfg)
        let cfg_keys: Vec<Key> = crates
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut h = KeyHasher::new();
                add_crate_cfg(&mut h, c, &self.opts, paths[i]);
                h.finish()
            })
            .collect();
        // Stale crates: (index, fingerprint)
        let mut stale: Vec<(usize, String)> = vec![];
        let mut replayed = FxMap::default();
        let mut check_context = vec![None; if checked_before || keep_check_inputs { crates.len() } else { 0 }];
        let mut discarded_keys = vec![None; check_context.len()];
        for &i in &order {
            let c = &crates[i];
            let deps = all_deps(i);
            // Allocator selection is a property of one final artifact. Two
            // independent binaries may each use a different allocator.
            if !c.lib || c.test {
                let has_allocator = |k: usize| kept_facts[k].map_or_else(
                    || loaded[k].as_ref().is_some_and(|(text, _)| declares_allocator(text)),
                    |facts| facts.allocator,
                );
                let mut allocators = std::iter::once(i).chain(deps.iter().copied()).filter(|&k| has_allocator(k));
                if let (Some(a), Some(b)) = (allocators.next(), allocators.next()) {
                    let first = if a == i { "this crate" } else { &crates[a].name };
                    let e = format!("the `#[global_allocator]` in {first} conflicts with global allocator in: {}", crates[b].name);
                    if !checking {
                        return Err(e);
                    }
                    prep_err[i].get_or_insert(e);
                }
            }
            // The fingerprint: the compiler, the settings, own source, the dependency crates' interfaces. If it is the same as last time and the .o exists, do nothing
            let mut h = KeyHasher::new();
            h.add(&self.cid);
            h.add(&(self.opts.opt as u8));
            h.add(&self.opts.backend_id());
            h.add(&(c.lib as u8));
            h.add(&cfg_keys[i]);
            let (_, map) = loaded[i].as_mut().unwrap();
            // (the lines of included code: `line!()` and the locations after an `include!` follow them, also where the
            //  text does not change: `include!(\n"g.rs"\n)` in place of `include!("g.rs")`)
            if !map.included_code.is_empty() {
                h.add(&map.segs);
            }
            // The declared crate and its alias affect macro scope even when
            // configuration leaves the same number of spaces in the source.
            if !map.externs.is_empty() {
                h.add(&map.externs);
            }
            if !map.crate_aliases.is_empty() {
                h.add(&map.crate_aliases);
            }
            for f in &map.files {
                h.add(portable_display(f, out_s));
            }
            let disabled_items = std::mem::take(&mut map.disabled_items);
            // The configured text has spaces in place of these items. Include
            // their written syntax so an edit of the same length is checked.
            for text in disabled_items.iter().flat_map(|file| file.texts()) {
                h.add(text);
            }
            for &j in &deps {
                h.add(&crates[j].name);
                h.add(&ifaces[j]);
                // (and the dependency's: what its generic code expands to)
                h.add(&cfg_keys[j]);
                let map = &loaded[j].as_ref().unwrap().1;
                if !map.crate_aliases.is_empty() {
                    h.add(&map.crate_aliases);
                }
                for f in &map.files {
                    h.add(portable_display(f, out_s));
                }
            }
            let alternate = !c.lib && !c.shared && !deps.is_empty() && !wasm && !checking && !self.opts.no_cache;
            let fingerprint = |text_key: Key| {
                // Keep the complete context and text fingerprints in
                // separate halves for independently editable binaries.
                if alternate { return format!("{}{}", key_hex(h.finish()), key_hex(text_key)); }
                let mut h = h.clone();
                h.add(&text_key);
                key_hex(h.finish())
            };
            if (checked_before || keep_check_inputs) && !c.shared && !c.test && c.proc_macro.is_none()
                && std::env::var_os("ZUSTC_NO_DISCARDED_CACHE").is_none()
                && (checking || out_dir.join(format!("{}.check-discarded", c.name)).is_file())
            {
                let mut ctx = h.clone();
                ctx.add(&self.opts.target.id());
                ctx.add(&self.opts.test);
                ctx.add(&c.edition);
                ctx.add(&c.env);
                ctx.add(&c.cap_lints);
                ctx.add(&c.aliases);
                for &j in &deps { ctx.add(&text_keys[j]); }
                check_context[i] = Some(ctx.finish());
            }
            let fp = fingerprint(text_keys[i]);
            if let Some(fps) = &mut check_fps {
                fps[i] = if alternate {
                    let mut h = h.clone();
                    h.add(&text_keys[i]);
                    key_hex(h.finish())
                } else {
                    fp.clone()
                };
            }
            let fp_path = out_dir.join(format!("{}.fp", c.name).as_str());
            let op = out_dir.join(format!("{}.o", c.name).as_str());
            // Editors need type records and must still run the check.
            if checked_before && let Ok(data) = std::fs::read(out_dir.join(format!("{}.chk", c.name).as_str())) {
                if data == fp.as_bytes() {
                    if self.opts.time { eprintln!("  {:<12} fresh (checked)", c.name); }
                    continue;
                }
                if let Some(errors) = failed_check(&data, failed_check_key(&fp, out_s, &deps, &text_keys)) {
                    if self.opts.time { eprintln!("  {:<12} fresh (checked, errors)", c.name); }
                    replayed.insert(i, errors);
                    continue;
                }
            }
            let prior = (!self.opts.no_cache && self.ws_diags.is_none() && op.exists())
                .then(|| std::fs::read_to_string(fp_path.as_path()).ok()).flatten();
            if prior.as_ref() == Some(&fp) {
                if self.opts.time {
                    eprintln!("  {:<12} fresh", c.name);
                }
                rep.crates.push((c.name.clone(), BuildReport::default()));
                continue;
            }
            // (a crate of a registry package another project built: its object and its expansion from the store)
            if let Some(st) = self.opts.store.as_ref().filter(|_| c.shared && c.proc_macro.is_none() && !self.opts.no_cache && self.ws_diags.is_none()) {
                if disabled_items.iter().all(|d| d.error().is_none()) && st.restore(&store_key(&fp), out_dir, &c.name) {
                    let _ = crate::fsw::write(fp_path.as_path(), &fp);
                    let _ = std::fs::remove_file(out_dir.join(format!("{}.fp2", c.name).as_str()));
                    if self.opts.time {
                        eprintln!("  {:<12} from the store", c.name);
                    }
                    changed[i] = true;
                    rep.from_store += 1;
                    rep.crates.push((c.name.clone(), BuildReport::default()));
                    continue;
                }
            }
            if let Some(e) = disabled_items.iter().find_map(crate::srcmap::DisabledItems::error) {
                if checking {
                    prep_err[i].get_or_insert(e);
                } else {
                    return Err(e);
                }
            }
            // If the previously compiled text was exactly its input and the
            // coarse fingerprint still covers all other inputs, the editable
            // slot needs no expansion or reachability pass. Discard fp2:
            // the next dependency change must compute a new precise key.
            if alternate && !self.opts.opt && !c.test && prior.is_some()
                && !deps.iter().any(|&j| crates[j].proc_macro.is_some())
                && let Some((own, map)) = &loaded[i]
                && !map.volatile && map.inputs.len() == 1 && map.included_code.is_empty() && map.externs.is_empty()
                && own.len() <= 256 * 1024 && own.contains("print")
                && messages::update(&op, own, &fp, None, |old| fingerprint(crate::key::text_key(old.as_bytes()))).is_some()
            {
                if self.opts.time {
                    eprintln!("  {:<12} updated message data before expansion", c.name);
                }
                changed[i] = true;
                rep.objects_written += 1;
                rep.crates.push((c.name.clone(), BuildReport::default()));
                continue;
            }
            // Reuse saved revisions only within the same build context.
            // If the context changed, consider only the same source.
            if alternate && let Some(old) = prior
                && old.len() == fp.len()
                && let edit = old.starts_with(&fp[..32])
                && (if edit {
                    // Both debug and release include the optimization
                    // mode and backend in the context fingerprint.
                    !self.opts.test && !c.test
                        && loaded[i].as_ref().is_some_and(|(_, map)| !map.volatile)
                        // A workspace image already keeps compiled code for
                        // small edits. Avoid copying and hashing another
                        // entire object on those incremental paths.
                        && !op.with_extension("wimage").is_file()
                } else {
                    old.ends_with(&fp[32..])
                })
                && let Some(written) = previous_binary_object(&op, &old, &fp, edit, self.opts.opt)?
            {
                if self.opts.time {
                    let why = if edit { "source" } else { "dependency interface" };
                    eprintln!("  {:<12} fresh (previous {why})", c.name);
                }
                changed[i] = written;
                if written {
                    rep.objects_written += 1;
                }
                rep.crates.push((c.name.clone(), BuildReport::default()));
                continue;
            }
            stale.push((i, fp));
        }
        // (check_workspace_with's `only`: just those are checked; their dependencies are still prepared for their
        // interfaces below)
        let wanted_v: Vec<bool> = crates.iter().map(|c| self.ws_only.as_ref().is_none_or(|o| o.contains(&c.name))).collect();
        let wanted = |i: usize| wanted_v[i];
        stale.retain(|&(i, _)| wanted(i));
        // (a zago check of one crate (check_one's marks): its caches read beside its preparation. Not of more, which
        // forks only from a process of one thread (single_threaded))
        if !cfg!(target_arch = "wasm32") && checking && stale.len() == 1 && !self.opts.no_cache && !self.record_types && self.ws_only.is_none() && self.ws_overlay.is_empty() {
            let name = &crates[stale[0].0].name;
            for p in [out_dir.join(format!("{name}.cache").as_str()), out_dir.join(format!("{name}.check-cache").as_str())] {
                let q = p.clone();
                self.ws_cache_reads.push((p, std::thread::spawn(move || crate::build_cache::BuildCache::open(q.as_path()))));
            }
        }
        // The sources a stale crate uses: for itself, its expansion with only the dependency crates' macros attached; for the dependency crates,
        // their expansion with the bodies of non-generic fns removed (stub::interface_text). Both are made only once per crate
        // (re-expanding and re-analyzing the whole source of the dependency crates on the user's side would, with many dependencies, scale with the size of the transitive dependencies)
        // (proc macros expand only here: with them, ZUSTC_NO_DEP_STUB does not turn it off)
        let reuse = std::env::var_os("ZUSTC_NO_DEP_STUB").is_none() || crates.iter().any(|c| c.proc_macro.is_some());
        let mut fp2s: Vec<(usize, String)> = vec![];
        // (for each stale crate, the items of the dependency crates' interfaces reachable by name: only those are passed to the user)
        // (with the reach that leaves out the bodies the record does, if it leaves out any: Reach)
        let mut reach_of: Vec<Option<(Vec<(usize, usize)>, Option<Vec<(usize, usize)>>)>> = vec![None; crates.len()];
        let mut dep_items_all: Vec<Option<Vec<crate::stub::StubItem>>> = (0..crates.len()).map(|_| None).collect();
        // (prepared below for the crates a stale one needs (need): their texts are megabytes, copied only for the others)
        let prepare = reuse && !stale.is_empty();
        let mut message_input = None;
        let mut own_v: Vec<Option<(String, crate::srcmap::SrcMap)>> = if prepare { vec![None; crates.len()] } else { loaded.clone() };
        let mut dep_v: Vec<Option<(String, crate::srcmap::SrcMap)>> = if prepare { vec![None; crates.len()] } else { loaded.clone() };
        self.ws_expanded = vec![false; crates.len()];
        self.ws_written = vec![None; crates.len()];
        if prepare {
            let t2 = now_ns();
            // (the kept interfaces' spans decoded on threads (LateSpans): set in dep_v below, before the fingerprints)
            let mut late_spans: Vec<(usize, LateSpans)> = vec![];
            let mut pm_workers = crate::pm::Workers::default();
            let mut need = vec![false; crates.len()];
            let mut need_dep = vec![false; crates.len()];
            // (the crates compiled or checked here: only they read their own text's macro spans (own_v))
            let mut compiled = vec![false; crates.len()];
            for &(i, _) in &stale {
                need[i] = true;
                compiled[i] = true;
                for j in all_deps(i) {
                    need[j] = true;
                    need_dep[j] = true;
                }
            }
            for k in (0..crates.len()).filter(|&k| !need[k]) {
                own_v[k] = loaded[k].clone();
                dep_v[k] = loaded[k].clone();
            }
            let mut pub_uses: Vec<Option<Vec<(String, String, String)>>> = vec![None; crates.len()];
            let mut location_exports = vec![None; crates.len()];
            let mut macro_aliases = vec![None; crates.len()];
            // (the own texts of the dependencies kept with their interface only, read when asked)
            let mut own_texts = OwnTexts::new(crates.len());
            let mut defs: Vec<String> = (0..crates.len()).map(|i| {
                if !need[i] { return String::new(); }
                // Cache the form that dependents consume. Qualifying $crate
                // rescans every exported macro, even on a one-line app edit.
                let source = &loaded[i].as_ref().unwrap().0;
                let name = &crates[i].name;
                self.kept_text_by(out_dir, name, "macro-defs", &[text_keys[i], crate::key::text_key(name.as_bytes())], || {
                    let mut qualified = String::new();
                    crate::macros::append_dependency_macros(&mut qualified, &crate::macros::macro_defs(source), name);
                    Some(qualified)
                }).unwrap_or_default()
            }).collect();
            let jobs = if self.opts.jobs > 1 && !checking && !self.opts.no_cache
                && compiled.iter().filter(|v| **v).take(3).count() >= 3
                && std::env::var_os("ZUSTC_NO_PAR_EXPAND").is_none()
            { self.opts.jobs } else { 1 };
            let mut queue = expansion::Queue::new(&order, crates, jobs, |i| {
                if need[i] && compiled[i] { loaded[i].as_ref().map_or(0, |(t, _)| t.len()) } else { 0 }
            });
            while let Some((i, ahead)) = queue.next() {
                if !need[i] || (checking && (prep_err[i].is_some() || all_deps(i).iter().any(|&j| prep_err[j].is_some()))) {
                    continue;
                }
                // (the text as loaded, copied only where an expansion needs it: a kept one reads its key)
                let (text, map) = loaded[i].as_ref().map(|(t, m)| (t.as_str(), m.clone())).unwrap();
                let dependencies = all_deps(i);
                let mut dd = String::new();
                let mut macro_editions = Vec::new();
                let mut macro_reexports = Vec::new();
                let dep_offset = text.len() + crate::macros::DEP_MACROS_MARKER.len();
                let edition = crates[i].edition.unwrap_or(self.opts.edition);
                // (the proc-macro crates it reaches: directly, or through the libraries that re-export their macros)
                let mut pms: Vec<crate::pm::Lib> = vec![];
                let mut pm_err = None;
                for &j in &dependencies {
                    let start = dd.len();
                    dd.push_str(&defs[j]);
                    let dep_edition = crates[j].edition.unwrap_or(self.opts.edition);
                    if dd.len() > start {
                        macro_editions.push((start, dd.len(), dep_edition));
                        if crates[j].lib && crates[i].deps.contains(&crates[j].name)
                            && let Some((source, _)) = &own_v[j]
                        {
                            let aliases = macro_aliases[j].get_or_insert_with(|| {
                                let make = || crate::macros::exported_macro_aliases(&own_texts.text(source, j), &crates[j].name, &defs[j]);
                                let keys = [own_texts.key(source, j), crate::key::text_key(defs[j].as_bytes())];
                                match self.kept_text_by(out_dir, &crates[j].name, "macro-aliases", &keys, || encode_paths(&make())) {
                                    Some(text) => decode_paths(&text),
                                    None => make(),
                                }
                            });
                            if !aliases.is_empty() {
                                let mut roots: Vec<_> = crates[i].aliases.iter()
                                    .filter(|(_, actual)| actual == &crates[j].name)
                                    .map(|(alias, _)| alias.clone()).collect();
                                if roots.is_empty() && !crates[i].aliases.iter().any(|(alias, _)| alias == &crates[j].name) {
                                    roots.push(crates[j].name.clone());
                                }
                                // A source-level extern alias is also a root for
                                // paths to exported macros, even if named core.
                                for declaration in &map.externs {
                                    let mut names = extern_names(std::slice::from_ref(declaration));
                                    if let (Some(original), Some(alias)) = (names.next(), names.next())
                                        && alias != "_" && roots.iter().any(|r| r == original)
                                        && !roots.iter().any(|r| r == alias)
                                    {
                                        roots.push(alias.to_owned());
                                    }
                                }
                                macro_reexports.push(crate::macros::DependencyMacroReexports {
                                    roots, definitions: dep_offset + start..dep_offset + dd.len(), aliases: aliases.clone(),
                                });
                            }
                        }
                    }
                    if let Some(p) = &crates[j].proc_macro {
                        match pm_workers.load(&crates[j].name, p, self.opts.time) {
                            Ok(mut l) => {
                                l.derive_helpers.clone_from(&crates[j].derive_helpers);
                                pms.push(l);
                            }
                            Err(e) => {
                                pm_err = Some(format!("the proc-macro crate `{}`: {e}", crates[j].name));
                                break;
                            }
                        }
                    }
                }
                if let Some(error) = extern_macro_error(text, &map, &crates[i], &dependencies, crates, &macro_aliases) {
                    let error = map.relocate_err(&error);
                    if !checking {
                        queue.failed(i, error);
                        continue;
                    }
                    prep_err[i] = Some(error);
                    continue;
                }
                if let Some(e) = pm_err {
                    if !checking {
                        queue.failed(i, format!("crate `{}`: {e}", crates[i].name));
                        continue;
                    }
                    prep_err[i] = Some(e);
                    continue;
                }
                // (which of their macros the libraries re-export, and under what names: `re::answer!()`. From their
                // expanded text, prepared before this crate's: a `pub use` a macro of theirs gives counts too)
                if !pms.is_empty() {
                    // (a library's path through a dependency under another name starts from the dependency: `pub use
                    // derive::Describe;` with `derive = { package = "pm" }` is pm's)
                    let through = |k: usize, root: &str| -> String { crates[k].aliases.iter().find(|x| x.0 == root).map_or(root, |x| x.1.as_str()).to_string() };
                    for &j in &dependencies {
                        if crates[j].proc_macro.is_none() {
                            let uses = pub_uses[j].get_or_insert_with(|| {
                                // (its own text, else its text as loaded: read only when it is not kept)
                                let (source, key) = match &own_v[j] {
                                    Some((own, _)) => (own.as_str(), own_texts.key(own, j)),
                                    None => (loaded[j].as_ref().unwrap().0.as_str(), text_keys[j]),
                                };
                                let text = || if own_v[j].is_some() { own_texts.text(source, j) } else { std::borrow::Cow::Borrowed(source) };
                                let make = || encode_triples(&crate::pm::pub_uses(&text()));
                                match self.kept_text_by(out_dir, &crates[j].name, "pub-uses", &[key], make) {
                                    Some(text) => decode_triples(&text),
                                    None => crate::pm::pub_uses(&text()),
                                }
                            });
                            if crates[j].aliases.is_empty() {
                                crate::pm::note_reexports(&mut pms, &crates[j].name, uses);
                            } else {
                                let uses: Vec<(String, String, String)> = uses.iter().map(|(r, n, a)| (through(j, r), n.clone(), a.clone())).collect();
                                crate::pm::note_reexports(&mut pms, &crates[j].name, &uses);
                            }
                        }
                    }
                    // (the re-exports under this crate's names for the libraries: a library under another name gives
                    // them under that name, `f::answer!()` with `pub use pm::answer;` in facade and `f = { package =
                    // "facade" }`; a library's own name that the crate gives another dependency is that one's. Read from
                    // the notes as the libraries gave them, so one name's routes are not copied to another's: with `f =
                    // facade` and `g = f`, `g::answer!()` is the crate f's)
                    let aliases = &crates[i].aliases;
                    if !aliases.is_empty() {
                        for l in pms.iter_mut() {
                            for v in std::mem::take(&mut l.via) {
                                for (a, _) in aliases.iter().filter(|x| x.1 == v.0) {
                                    l.via.push((a.clone(), v.1.clone(), v.2.clone()));
                                }
                                if !aliases.iter().any(|x| x.0 == v.0) {
                                    l.via.push(v);
                                }
                            }
                            // (a proc-macro dependency under another name: its macros through that name, `derive::Describe`;
                            // its own name, when the crate gives it to another dependency, is that one's: `pm_a::answer!()`
                            // with `pm_a = { package = "pm_b" }`)
                            for (a, _) in aliases.iter().filter(|x| x.1 == l.name) {
                                l.via.push((a.clone(), "*".to_string(), "*".to_string()));
                            }
                            l.named = !aliases.iter().any(|x| x.0 == l.name);
                        }
                    }
                }
                let mut builtin_reexports = Vec::new();
                if text.contains('!') || dd.contains('!') {
                    for &j in &dependencies {
                        if !crates[j].lib {
                            continue;
                        }
                        let exports = location_exports[j].get_or_insert_with(|| {
                            let (source, _) = loaded[j].as_ref().unwrap();
                            let source = unwrap_workspace_lib(source, &crates[j]);
                            let make = || crate::macros::exported_builtin_macros(source, &crates[j].name);
                            let encode = || encode_paths(&make().into_iter().map(|(path, m)| (path, builtin_name(m).to_string())).collect::<Vec<_>>());
                            // (the text as loaded, by its key, unwrapped as its spec tells)
                            let key = {
                                let mut h = KeyHasher::new();
                                h.add("unwrapped");
                                h.add(&text_keys[j]);
                                h.add(&crates[j].lib);
                                h.add(&crates[j].name);
                                h.finish()
                            };
                            match self.kept_text_by(out_dir, &crates[j].name, "builtin-macros", &[key], encode) {
                                Some(text) => decode_paths(&text).into_iter().filter_map(|(path, m)| Some((path, builtin_of(&m)?))).collect::<Vec<_>>(),
                                None => make(),
                            }
                        });
                        for (path, builtin) in exports {
                            builtin_reexports.push((path.clone(), *builtin));
                            for (alias, _) in crates[i].aliases.iter().filter(|(_, actual)| *actual == crates[j].name) {
                                let mut renamed = path.clone();
                                renamed[0] = alias.clone();
                                builtin_reexports.push((renamed, *builtin));
                            }
                        }
                    }
                }
                let source_files = if !pms.is_empty() || !builtin_reexports.is_empty()
                    || kept_facts[i].map_or_else(|| crate::macros::may_use_file_macro(&text), |f| f.file_macro) || crate::macros::may_use_file_macro(&dd)
                {
                    Some(map.source_files(false).into_boxed_slice())
                } else {
                    None
                };
                // Expand line! in the defining file. When a generic body is
                // instantiated downstream its line base carries the crate tag.
                let expand_lines = crate::macros::may_use_line_macro(&text) || crate::macros::may_use_line_macro(&dd);
                // Cache the expansion, its interface, and any generated macro exports together.
                let mut kh = KeyHasher::new();
                let mut rk = KeyHasher::new();
                kh.add(&self.cid);
                rk.add(&self.cid);
                // (the text by its key (text_keys): it is megabytes)
                kh.add(&text_keys[i]);
                if !map.externs.is_empty() {
                    kh.add(&map.externs);
                    rk.add(&map.externs);
                }
                kh.add(&dd);
                rk.add(&dd);
                if !macro_reexports.is_empty() {
                    kh.add(&macro_reexports);
                    // (their definitions' places after the text: from its end)
                    rk.add(&macro_reexports.iter().map(|d| (&d.roots, d.definitions.start - dep_offset, d.definitions.end - dep_offset, &d.aliases))
                        .collect::<Vec<_>>());
                }
                // (for a splice, the files and segments without their lines: an edit in one file moves the lines of
                // those after it (and of its own part after a module of another file), and a `file!()` stays in its
                // file. A `line!()` through a re-export, which would move, keeps the edit to its lines)
                if let Some(files) = &source_files {
                    kh.add(files);
                    rk.add(&files.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>());
                }
                if !builtin_reexports.is_empty() {
                    kh.add(&builtin_reexports);
                    rk.add(&builtin_reexports);
                }
                if !builtin_reexports.is_empty() || expand_lines {
                    kh.add(&map.segs);
                    if expand_lines {
                        // Includes can move physical lines independently of edits to the
                        // loaded text. Require an exact segment key for either such input.
                        rk.add(&map.included.is_empty());
                    } else {
                        rk.add(&map.segs.iter().map(|&(_, file, _)| file).collect::<Vec<_>>());
                    }
                }
                kh.add(&crates[i].deps);
                rk.add(&crates[i].deps);
                if !defs[i].is_empty() || !dd.is_empty() || !pms.is_empty() {
                    for &j in &dependencies {
                        kh.add(&ifaces[j]);
                        rk.add(&ifaces[j]);
                        kh.add(&cfg_keys[j]);
                        rk.add(&cfg_keys[j]);
                    }
                }
                // (the expansion's cfg follows the target: `cfg(target_arch = "wasm32")` in a macro's output)
                kh.add(&self.opts.backend_id());
                rk.add(&self.opts.backend_id());
                add_crate_cfg(&mut kh, &crates[i], &self.opts, paths[i]);
                add_crate_cfg(&mut rk, &crates[i], &self.opts, paths[i]);
                // (the proc macros' dylibs: also when one is rebuilt in place)
                for &j in &dependencies {
                    if crates[j].proc_macro.is_some() {
                        add_crate_cfg(&mut kh, &crates[j], &self.opts, paths[j]);
                        add_crate_cfg(&mut rk, &crates[j], &self.opts, paths[j]);
                    }
                }
                for l in &pms {
                    for (c, a, o) in &l.via {
                        kh.add(&format!("{}:{c}:{a}:{o}", l.name));
                        rk.add(&format!("{}:{c}:{a}:{o}", l.name));
                    }
                }
                let mixed = macro_editions.iter().any(|&(_, _, definition)| definition != edition);
                let needs_lint_context = !macro_editions.is_empty()
                    && LINT_CONTEXT.iter().enumerate().any(|(k, lint)| {
                        kept_facts[i].map_or_else(|| memchr::memmem::find(text.as_bytes(), lint.as_bytes()).is_some(), |f| f.lints[k])
                            || memchr::memmem::find(dd.as_bytes(), lint.as_bytes()).is_some()
                    });
                let track_macro_spans = mixed || needs_lint_context;
                let track_proc_locations = pms.iter().any(crate::pm::Lib::has_native_worker);
                let prepare_stub = !track_proc_locations || crates[i].lib || need_dep[i];
                // (with macro spans, the cache holds them too, and they follow the editions of the macros' definitions)
                if track_macro_spans {
                    kh.add("macro spans");
                    rk.add("macro spans");
                    kh.add(&macro_editions);
                    rk.add(&macro_editions);
                }
                if track_proc_locations {
                    kh.add("proc-macro locations");
                    rk.add("proc-macro locations");
                }
                if !prepare_stub {
                    kh.add("own expansion only");
                    rk.add("own expansion only");
                }
                let pkey = key_hex(kh.finish());
                // (the key of all but the text: a local crate's last text and expansion are for its next edit's (splice_expansion))
                rk.add("splice");
                let splice_key = |segs: &[(u32, u32, u32)]| {
                    let mut key = rk.clone();
                    if expand_lines { key.add(segs); }
                    key_hex(key.finish())
                };
                let rkey = splice_key(&map.segs);
                let pp = out_dir.join(format!("{}.prep", crates[i].name).as_str());
                let cache_expansion = !self.opts.no_cache;
                // (`--no-cache`: expanded again, also a proc macro's output, which may read files of its own)
                // (a dependency not compiled here, kept: its interface and exports read, not its own text, which
                // own_texts reads when asked (a library's macro aliases and re-exports, kept by its cache key))
                if cache_expansion && !compiled[i] && std::env::var_os("ZUSTC_NO_LAZY_OWN").is_none()
                    && let Some(p) = read_prep_iface(pp.as_path(), pkey.as_bytes(), track_proc_locations && !track_macro_spans, track_macro_spans, prepare_stub)
                {
                    // (a cached proc macro's output, as when the whole is read: its own text looked at only until
                    // one is found)
                    let pm = crate::lexer::PM_MARK;
                    if !pms.is_empty() && !crate::lexer::PM_EXPANDED.load(std::sync::atomic::Ordering::Relaxed) {
                        let lazy = Some((pp.clone(), p.own_at, p.own_len));
                        let own_marked = || OwnTexts { lazy: vec![lazy.clone()], keys: vec![None] }.text("", 0).contains(pm);
                        if p.stub.contains(pm) || p.exports.contains(pm) || own_marked() {
                            crate::lexer::PM_EXPANDED.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                    let mut map = map;
                    map.macro_spans = None;
                    if let Some(late) = p.late_spans {
                        late_spans.push((i, late));
                    }
                    dep_v[i] = prepare_stub.then(|| {
                        let mut stub_map = map.clone();
                        stub_map.macro_spans = p.stub_spans;
                        (p.stub, stub_map)
                    });
                    own_v[i] = Some((String::new(), map));
                    own_texts.lazy[i] = Some((pp.clone(), p.own_at, p.own_len));
                    own_texts.keys[i] = Some(pkey.clone());
                    self.ws_expanded[i] = true;
                    crate::macros::append_dependency_macros(&mut defs[i], &p.exports, &crates[i].name);
                    continue;
                }
                let old_prep = cache_expansion.then(|| std::fs::read(pp.as_path()).ok()).flatten();
                if let Some(old) = old_prep.as_deref() {
                    if let Some((k, rest)) = split_line(old) {
                        if k == pkey.as_bytes() {
                            // (with macro spans: the own text's and the interface's (prep_spans), before the texts)
                            let (has_spans, rest) = if track_proc_locations && !track_macro_spans {
                                rest.strip_prefix(b"proc locations\n").map_or((false, rest), |rest| (true, rest))
                            } else {
                                (track_macro_spans, rest)
                            };
                            let (spans_ok, own_spans, stub_spans, rest) = match has_spans {
                                false => (true, None, None, rest),
                                true => match prep_spans(rest) {
                                    Some((own, stub, rest)) => {
                                        let read = |t: &[u8]| if t.is_empty() { Some(None) } else { crate::macro_spans::MacroSpans::from_bytes(t).map(Some) };
                                        // (a dependency's own spans, unless it is compiled here too: none is read of
                                        // them (ws_source reads its interface's). A large crate's are megabytes)
                                        let own = if compiled[i] { own } else { &[][..] };
                                        match (read(own), read(stub)) {
                                            (Some(o), Some(s)) => (true, o, s, rest),
                                            _ => (false, None, None, rest),
                                        }
                                    }
                                    None => (false, None, None, rest),
                                },
                            };
                            if spans_ok
                                && let Ok(rest) = std::str::from_utf8(rest)
                                && let Some((own_len, rest)) = rest.split_once('\n')
                                && let Some((exports_len, body)) = rest.split_once('\n')
                                && let (Ok(own_len), Ok(exports_len)) = (own_len.parse::<usize>(), exports_len.parse::<usize>())
                                && let Some(exports_start) = body.len().checked_sub(exports_len)
                                && own_len <= exports_start && body.is_char_boundary(own_len) && body.is_char_boundary(exports_start)
                            {
                                // (a cached proc macro's output: as when it expanded here, the hoisting looks
                                // for its marked lines)
                                if !pms.is_empty() && body.contains(crate::lexer::PM_MARK) {
                                    crate::lexer::PM_EXPANDED.store(true, std::sync::atomic::Ordering::Relaxed);
                                }
                                let mut map = map;
                                map.macro_spans = own_spans;
                                dep_v[i] = prepare_stub.then(|| {
                                    let mut stub_map = map.clone();
                                    stub_map.macro_spans = stub_spans;
                                    (body[own_len..exports_start].to_string(), stub_map)
                                });
                                own_v[i] = Some((body[..own_len].to_string(), map));
                                own_texts.keys[i] = Some(pkey.clone());
                                self.ws_expanded[i] = true;
                                crate::macros::append_dependency_macros(&mut defs[i], &body[exports_start..], &crates[i].name);
                                continue;
                            }
                        }
                    }
                }
                if edition >= 2018 && text.contains("#[") && text.contains("use ") && text.contains("::")
                    && let Some(error) = dependencies.iter().find_map(|&j| {
                        let name = &crates[j].name;
                        if !crates[i].deps.contains(name) || !text.contains(name) { return None; }
                        let dep = &loaded[j].as_ref()?.0;
                        imported_attribute_error(unwrap_workspace_lib(&text, &crates[i]), unwrap_workspace_lib(dep, &crates[j]), name)
                    })
                {
                    let error = map.relocate_err(&error);
                    if checking { prep_err[i] = Some(error); continue; }
                    queue.failed(i, format!("crate `{}`: {error}", crates[i].name));
                    continue;
                }
                // (a local crate's text changed in one place its expansion copies as it is: the last expansion with the edit
                // made in it (macros::splice_expansion), from the last text, kept beside it under the key of all but the
                // text. ZUSTC_SPLICE_VERIFY: expanded again too, and compared. With proc macros, an edit outside the items
                // they read (any with an attribute): their outputs, and the places of their tokens moved by the edit, are
                // the last expansion's)
                let splice_input = out_dir.join(format!("{}.prep-in", crates[i].name).as_str());
                let can_splice = cache_expansion && !crates[i].shared;
                let keep_lines = (expand_lines || builtin_reexports.iter().any(|&(_, builtin)| builtin == crate::macros::ReexportedBuiltinMacro::Line))
                    .then_some(map.segs.as_slice());
                let mut spliced = can_splice.then(|| old_prep.as_deref().and_then(|old| {
                    let input = std::fs::read_to_string(splice_input.as_path()).ok()?;
                    let (rk, rest) = input.split_once('\n')?;
                    let (pk, before) = rest.split_once('\n')?;
                    let (k, rest) = split_line(old)?;
                    let k = std::str::from_utf8(k).ok()?;
                    // (with macro spans, or proc macros' locations under their header: the own text's and the
                    // interface's (prep_spans). The interface is made again)
                    let proc_spans = !track_macro_spans && track_proc_locations && rest.starts_with(b"proc locations\n");
                    let rest = if proc_spans { &rest[b"proc locations\n".len()..] } else { rest };
                    let (own_spans, rest) = if track_macro_spans || proc_spans {
                        let (own, _, rest) = prep_spans(rest)?;
                        (if own.is_empty() { None } else { Some(crate::macro_spans::MacroSpans::from_bytes(own)?) }, rest)
                    } else {
                        (None, rest)
                    };
                    let rest = std::str::from_utf8(rest).ok()?;
                    let (own_len, rest) = rest.split_once('\n')?;
                    let (exports_len, body) = rest.split_once('\n')?;
                    let (own_len, exports_len) = (own_len.parse::<usize>().ok()?, exports_len.parse::<usize>().ok()?);
                    let exports_start = body.len().checked_sub(exports_len)?;
                    let check_shift = rk != rkey && expand_lines && map.included.is_empty() && before.len() < text.len();
                    if (rk != rkey && !check_shift) || pk != k || own_len > exports_start || !body.is_char_boundary(own_len) || !body.is_char_boundary(exports_start) {
                        if std::env::var_os("ZUSTC_SPLICE_LOG").is_some() {
                            eprintln!("splice {}: keys (rest {}, last {})", crates[i].name, rk == rkey, pk == k);
                        }
                        return None;
                    }
                    if !check_shift && !crates[i].lib && !crates[i].test && pms.is_empty() && own_spans.is_none() && exports_len == 0
                        && std::env::var_os("ZUSTC_NO_SPLICE").is_none()
                        && let Some(own) = messages::splice_print(before, &text, &body[..own_len], &dd)
                    {
                        return Some((own, String::new(), None));
                    }
                    let edit = crate::macros::splice_expansion(before, &text, &body[..own_len], &dd, keep_lines, !pms.is_empty())?;
                    if check_shift {
                        // splice_expansion checked that no macro after the insertion
                        // in this file can observe a moved line. Verify the previous
                        // map and the entire remaining key with just this shift undone.
                        let [e] = &edit.edits[..] else { return None };
                        if e.old_len != 0 || e.lines != 1 || rk != splice_key(&before_inserted_line(&map.segs, e.line)?) {
                            return None;
                        }
                    }
                    // (a proc macro's output, as when it expanded here: the hoisting looks for its marked lines)
                    if !pms.is_empty() && edit.text.contains(crate::lexer::PM_MARK) {
                        crate::lexer::PM_EXPANDED.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    let own_spans = own_spans.map(|mut spans| {
                        for e in &edit.edits {
                            spans.splice_edit(e.at, e.old_len, e.new_len, e.like, e.line, e.lines);
                        }
                        spans
                    });
                    Some((edit.text, body[exports_start..].to_string(), own_spans))
                })).flatten();
                if std::env::var_os("ZUSTC_SPLICE_LOG").is_some() {
                    eprintln!("splice {}: can {can_splice} (shared {}, spans {track_macro_spans}, proc {track_proc_locations}, pms {}, reexports {}, files {}), spliced {}",
                        crates[i].name, crates[i].shared, pms.len(), builtin_reexports.len(), source_files.is_some(), spliced.is_some());
                }
                let splice_check = if std::env::var_os("ZUSTC_SPLICE_VERIFY").is_some() { spliced.take() } else { None };
                let marker = crate::macros::DEP_MACROS_MARKER;
                let mut spans = (track_macro_spans || track_proc_locations).then(|| crate::macro_spans::MacroSpans::new(edition));
                let mut generated_exports = String::new();
                let was_spliced = spliced.is_some();
                let mut spliced_spans = None;
                let exp = if let Some((own, exports, own_spans)) = spliced {
                    generated_exports = exports;
                    spliced_spans = own_spans;
                    own
                } else if dd.is_empty() && !text.contains("macro_rules!") && pms.is_empty()
                    && !crate::macros::may_use_pin_module(&text) && source_files.is_none() && !expand_lines && !text.contains("module_path")
                {
                    text.to_string()
                } else {
                    let mut full = text.to_string();
                    full.push_str(marker);
                    full.push_str(&dd);
                    let mut cfg = workspace_cfg(&self.opts, &crates[i]);
                    for declaration in &map.externs {
                        if let Some(name) = extern_names(std::slice::from_ref(declaration)).last() {
                            cfg.extern_bindings.push(name.to_owned());
                        }
                    }
                    cfg.source_files = source_files;
                    cfg.macro_reexports = macro_reexports;
                    if !builtin_reexports.is_empty() || expand_lines {
                        cfg.source_lines = map.source_lines();
                    }
                    if !builtin_reexports.is_empty() {
                        cfg.builtin_reexports = builtin_reexports;
                    }
                    if track_macro_spans {
                        cfg.macro_editions = macro_editions.into_iter()
                            .map(|(start, end, edition)| (dep_offset + start, dep_offset + end, edition))
                            .collect();
                    }
                    crate::macros::EXPORTED.with(|c| c.borrow_mut().clear());
                    let crate_module = crates[i].lib.then_some(crates[i].name.as_str());
                    let items = (can_splice && splice_check.is_none() && !pms.is_empty()).then(|| {
                        let path = out_dir.join(format!("{}.pm-items", crates[i].name));
                        // The splice key also covers absolute macro definition
                        // offsets and line tables. Those move on an unrelated
                        // edit. Individual calls use relative locations and
                        // receive the expanded input and environment directly.
                        let mut context = KeyHasher::new();
                        context.add(&self.cid);
                        context.add(&self.opts.backend_id());
                        add_crate_cfg(&mut context, &crates[i], &self.opts, true);
                        for &j in &dependencies {
                            if crates[j].proc_macro.is_some() {
                                add_crate_cfg(&mut context, &crates[j], &self.opts, true);
                            }
                        }
                        (crate::pm::ItemCache::load(&mut pms, &path, &key_hex(context.finish())), path)
                    });
                    if ahead.is_none() && pms.is_empty()
                        && queue.start(i, &pkey, &full, &cfg, crate_module, &spans)
                    {
                        continue;
                    }
                    let (expanded, has_exports) = if let Some(done) = ahead.filter(|x| pms.is_empty() && x.reusable(&pkey)) {
                        done.finish(&full, &cfg, &crates[i], &mut spans, &mut generated_exports)
                    } else {
                        let arms = (can_splice && splice_check.is_none() && dd.len() >= 4096
                            && std::env::var_os("ZUSTC_NO_ARM_CACHE").is_none())
                            .then(|| crate::macros::ArmCache::new(out_dir.join(format!("{}.arms", crates[i].name)), self.cid));
                        let result = crate::macros::expand_workspace_cached(
                            &full, &cfg, &pms, crate_module, spans.as_mut(), &mut generated_exports, arms.as_ref(),
                        );
                        if result.is_ok() && let Some(arms) = arms {
                            arms.save();
                        }
                        (result, crate::macros::EXPORTED.with(|c| !c.borrow().is_empty()))
                    };
                    let expanded = expanded.and_then(|expanded| {
                        let own = match expanded {
                            Some(mut result) => {
                                if let Some(k) = memchr::memmem::find(result.as_bytes(), marker.as_bytes()) {
                                    result.truncate(k);
                                }
                                result
                            }
                            None => text.to_string(),
                        };
                        if has_exports && own.contains("use") {
                            // Libraries were wrapped in a module for the backend. Resolve their paths from
                            // the actual crate root, just like the binary's, before flattening that wrapper.
                            let interfaces: Vec<_> = dependencies.iter().filter_map(|&j| {
                                let (stub, _) = dep_v[j].as_ref()?;
                                Some((crates[j].name.as_bytes(), unwrap_workspace_lib(stub, &crates[j])))
                            }).collect();
                            let dep_name = |owner: &[u8], name: &[u8]| {
                                let c = if owner.is_empty() { &crates[i] } else { crates.iter().find(|c| c.name.as_bytes() == owner)? };
                                c.aliases.iter().find(|(alias, _)| alias.as_bytes() == name).map(|(_, d)| d.as_bytes())
                                    .or_else(|| c.deps.iter().find(|d| d.as_bytes() == name && !c.aliases.iter().any(|(_, actual)| actual == *d)).map(|d| d.as_bytes()))
                            };
                            if let Some(err) = export_beside_std_reexport(unwrap_workspace_lib(&text, &crates[i]),
                                unwrap_workspace_lib(&own, &crates[i]), cfg.edition, &interfaces, &dep_name) {
                                return Err(err);
                            }
                        }
                        Ok(own)
                    });
                    match expanded {
                        Ok(own) => {
                            if let Some((cache, path)) = items { cache.save(path); }
                            own
                        }
                        Err(e) if checking => {
                            prep_err[i] = Some(map.relocate_err(&e));
                            continue;
                        }
                        Err(e) => {
                            queue.failed(i, format!("crate `{}`: {}", crates[i].name, map.relocate_err(&e)));
                            continue;
                        }
                    }
                };
                let crate_module = crates[i].lib.then_some(crates[i].name.as_str());
                if let Some(origins) = &mut spans {
                    origins.truncate(exp.len());
                }
                let mut map = map;
                map.macro_spans = spans.filter(|spans| spans.has_proc_locations() || track_macro_spans && spans.has_macro_context());
                if was_spliced {
                    map.macro_spans = spliced_spans;
                }
                // (a spliced expansion is the lowered one's)
                let exp = if was_spliced { exp } else {
                    crate::macros::lower_std_macro_aliases_with_spans(&exp, crate_module, map.macro_spans.as_mut()).unwrap_or(exp)
                };
                let spans_text = |spans: &Option<crate::macro_spans::MacroSpans>| spans.as_ref().map_or(String::new(), crate::macro_spans::MacroSpans::to_text);
                if let Some((own, exports, own_spans)) = &splice_check
                    && (*own != exp || *exports != generated_exports || spans_text(own_spans) != spans_text(&map.macro_spans))
                {
                    if let Ok(dump) = std::env::var("ZUSTC_SPLICE_VERIFY_DUMP") {
                        let _ = std::fs::write(format!("{dump}.spliced"), own);
                        let _ = std::fs::write(format!("{dump}.expanded"), &exp);
                        let _ = std::fs::write(format!("{dump}.spliced.spans"), spans_text(own_spans));
                        let _ = std::fs::write(format!("{dump}.expanded.spans"), spans_text(&map.macro_spans));
                    }
                    return Err(format!("internal: the spliced expansion of crate `{}` differs from its expansion", crates[i].name));
                }
                // A binary with no dependents only needs its own expansion and diagnostic locations.
                let stub = prepare_stub.then(|| {
                    let mut stub_map = map.clone();
                    let mut text = crate::stub::interface_text_with_spans(&exp, stub_map.macro_spans.as_mut());
                    // (without the comments, doc attributes and blanked-out whitespace no dependent reads: every pass
                    // over a dependent's source reads its dependencies' interfaces too)
                    if std::env::var_os("ZUSTC_NO_COMPACT").is_none() {
                        text = crate::stub::compact_with_spans(&text, stub_map.macro_spans.as_mut());
                    }
                    stub_map.macro_spans = stub_map.macro_spans.filter(|spans| spans.has_proc_locations() || track_macro_spans);
                    (text, stub_map)
                });
                if cache_expansion {
                    let mut file = format!("{pkey}\n").into_bytes();
                    if track_macro_spans || map.macro_spans.is_some() {
                        if !track_macro_spans {
                            file.extend_from_slice(b"proc locations\n");
                        }
                        let bytes = |m: &crate::srcmap::SrcMap| m.macro_spans.as_ref().map_or(vec![], crate::macro_spans::MacroSpans::to_bytes);
                        let (own_spans, stub_spans) = (bytes(&map), stub.as_ref().map_or_else(Vec::new, |(_, map)| bytes(map)));
                        file.extend_from_slice(format!("{} {}\n", own_spans.len(), stub_spans.len()).as_bytes());
                        file.extend_from_slice(&own_spans);
                        file.extend_from_slice(&stub_spans);
                    }
                    let stub_text = stub.as_ref().map_or("", |(text, _)| text.as_str());
                    file.extend_from_slice(format!("{}\n{}\n{exp}{stub_text}{generated_exports}", exp.len(), generated_exports.len()).as_bytes());
                    let _ = crate::fsw::write(pp.as_path(), file);
                    if can_splice {
                        let _ = crate::fsw::write(splice_input.as_path(), format!("{rkey}\n{pkey}\n{text}"));
                    }
                }
                if Some(&i) == order.last() && !crates[i].lib && !crates[i].test && pms.is_empty()
                    && map.macro_spans.is_none() && generated_exports.is_empty() && !dd.contains("print")
                {
                    message_input = Some(text);
                }
                crate::macros::append_dependency_macros(&mut defs[i], &generated_exports, &crates[i].name);
                dep_v[i] = stub;
                own_v[i] = Some((exp, map));
                if cache_expansion {
                    own_texts.keys[i] = Some(pkey.clone());
                }
                self.ws_expanded[i] = true;
            }
            queue.finish()?;
            // (of the crates compiled or checked here: a capped crate's own text with its lint levels capped, as its
            // analysis reads it, those its dependencies' macros wrote in it too; not the text its exported macros came
            // from, which its dependents expand as written. Another's own text as written, where an expansion changed
            // it (CrateCtx::written: whether it denies a lint is asked where one is checked; a text that names neither
            // level denies none, and is neither compared nor copied))
            for i in (0..crates.len()).filter(|&i| compiled[i]) {
                let Some((own, _)) = own_v[i].as_mut() else { continue };
                if crates[i].cap_lints {
                    // Keep the rewritten source for an uncapped downstream
                    // crate, but avoid walking every byte without a lint level.
                    if may_deny_lint(own) && let Some(capped) = super::cap_lint_levels(own) {
                        *own = capped;
                    }
                } else if let Some((text, _)) = &loaded[i]
                    && text.contains('#')
                    && may_deny_lint(text)
                    && *own != *text
                {
                    self.ws_written[i] = Some(std::sync::Arc::from(text.as_str()));
                }
            }
            if self.opts.time {
                eprintln!("  {:<12} {:>8.2} ms", "(prepare)", (now_ns() - t2) as f64 / 1e6);
            }
            if checking {
                stale.retain(|&(i, _)| prep_err[i].is_none() && all_deps(i).iter().all(|&j| prep_err[j].is_none()));
            }
            // An explicitly typed integer in a discarded runtime call cannot
            // affect checking. Match the complete loaded and expanded source
            // around the changed digits, including the dependency context.
            if checked_before || keep_check_inputs {
                stale.retain(|(i, fp)| {
                    let i = *i;
                    let (Some(context), Some((src, raw)), Some((expanded, map))) =
                        (check_context[i], &loaded[i], &own_v[i]) else { return true };
                    if raw.volatile || raw.cfg_err.is_some() || map.cfg_err.is_some()
                        || !raw.included_code.is_empty() || !map.pending_includes.is_empty()
                    {
                        return true;
                    }
                    let mut h = KeyHasher::new();
                    h.add(&context);
                    for m in [raw, map] {
                        h.add(&m.macro_spans);
                        h.add(&m.segs);
                        h.add(&m.colfix);
                    }
                    let Some(key) = discarded::key(h.finish(), src, expanded) else { return true };
                    discarded_keys[i] = Some(key);
                    if !checking { return true; }
                    let name = &crates[i].name;
                    if std::fs::read(out_dir.join(format!("{name}.check-discarded"))).is_ok_and(|b| b == key.to_le_bytes()) {
                        let _ = crate::fsw::write(out_dir.join(format!("{name}.chk")), fp);
                        if self.opts.time { eprintln!("  {name:<12} fresh (checked, discarded integer)"); }
                        return false;
                    }
                    true
                });
            }
            // The precise fingerprint: own (expanded) source, and the items of the dependency crates' interfaces reachable by name from it.
            // If it is the same as last time, do not rebuild (only unused parts of the dependency crates changed: since the bodies are removed, the signatures of the fns of
            // dependencies' dependencies have no effect unless their names are reached from, e.g., the bodies of the generic fns calling them)
            let t3 = now_ns();
            let mut dep_items: Vec<Option<Vec<crate::stub::StubItem>>> = (0..crates.len()).map(|_| None).collect();
            // (whether dep_items[j] is whole, not its ranges only (dep_stub_items), and the key of its interface)
            let mut whole_items = vec![false; crates.len()];
            let mut item_keys: Vec<Option<String>> = vec![None; crates.len()];
            let verify_reach = std::env::var_os("ZUSTC_DEP_PART_VERIFY").is_some();
            // (a check reaches a trait's provided fns by their names (reach_by_name): a build, with the trait)
            let trait_fns = checking && std::env::var_os("ZUSTC_NO_TRAIT_FN_REACH").is_none();
            let mut keep: Vec<(usize, String)> = vec![];
            // (the stale crates' dependencies' interface keys and their items' ranges (what a kept reach reads), read
            // beside each other: megabytes of interfaces, hashed, and their items' files decoded)
            let mut pre_items: Vec<Option<(Vec<crate::stub::StubItem>, bool)>> = (0..crates.len()).map(|_| None).collect();
            // (and each stale crate's kept reach (<name>.reach), under the key it was kept by: compared below)
            let mut pre_reach: Vec<Option<Option<(String, ReachWords, Reach)>>> = (0..crates.len()).map(|_| None).collect();
            if !cfg!(target_arch = "wasm32") {
                let mut want = vec![false; crates.len()];
                for &(i, _) in &stale {
                    for j in all_deps(i) {
                        want[j] = dep_v[j].is_some();
                    }
                }
                let mut by_size: Vec<(usize, usize)> = (0..crates.len()).filter(|&j| want[j]).map(|j| (dep_v[j].as_ref().unwrap().0.len(), j)).collect();
                by_size.sort_unstable_by(|a, b| b.cmp(a));
                let n = self.opts.jobs.clamp(1, 4).min(by_size.len());
                let mut parts: Vec<(usize, Vec<usize>)> = vec![(0, vec![]); n];
                for (sz, j) in by_size {
                    let p = parts.iter_mut().min_by_key(|p| p.0).unwrap();
                    p.0 += sz;
                    p.1.push(j);
                }
                let (cid, no_cache, dep_v) = (self.cid, self.opts.no_cache, &dep_v);
                let reaches: Vec<(usize, Vec<usize>)> = if no_cache { vec![] } else { stale.iter().map(|&(i, _)| (i, all_deps(i))).collect() };
                let got: Vec<Vec<(usize, String, (Vec<crate::stub::StubItem>, bool))>> = std::thread::scope(|sc| {
                    let reads = (!reaches.is_empty()).then(|| sc.spawn(|| {
                        reaches.iter().map(|(i, deps)| (*i, read_kept_reach(out_dir.join(reach_file_name(&crates[*i].name, trait_fns).as_str()).as_path(), deps))).collect::<Vec<_>>()
                    }));
                    let hs: Vec<_> = parts.into_iter().map(|(_, js)| sc.spawn(move || {
                        js.into_iter().map(|j| {
                            let text = &dep_v[j].as_ref().unwrap().0;
                            let key = stub_items_key(cid, text);
                            let items = dep_stub_items(no_cache, out_dir, &crates[j].name, text, &key, false);
                            (j, key, items)
                        }).collect()
                    })).collect();
                    for (i, r) in reads.and_then(|h| h.join().ok()).unwrap_or_default() {
                        pre_reach[i] = Some(r);
                    }
                    hs.into_iter().map(|h| h.join().unwrap_or_default()).collect()
                });
                for (j, key, items) in got.into_iter().flatten() {
                    item_keys[j] = Some(key);
                    pre_items[j] = Some(items);
                }
            }
            for (j, late) in late_spans {
                match late.decoding.join().ok().flatten() {
                    Some(spans) => {
                        if let Some((_, map)) = dep_v[j].as_mut() {
                            map.macro_spans = Some(spans);
                        }
                    }
                    // (as a lazily read own text (OwnTexts::text): the cache changed under the build. Removed, it is made
                    // again by the next build)
                    None => {
                        let _ = std::fs::remove_file(late.path.as_path());
                        return Err(format!("internal: the expansion cache {} changed while it was read (removed: build again)", late.path.display()));
                    }
                }
            }
            for (i, fp) in std::mem::take(&mut stale) {
                let deps = all_deps(i);
                let (own, own_map) = own_v[i].as_ref().unwrap();
                for &j in &deps {
                    if item_keys[j].is_none() {
                        item_keys[j] = Some(self.stub_items_key(&dep_v[j].as_ref().unwrap().0));
                    }
                }
                // (the reach of the last build with the same own identifiers and interfaces: <name>.reach. With it the
                // interfaces' items are read for their ranges only (pruning reads those), their names not)
                let reach_file = out_dir.join(reach_file_name(&crates[i].name, trait_fns).as_str());
                // (the record of the bodies the crate's builds leave out (session/bodies.rs): read by build_one, and by
                // check_one for zago check. The reach reads only the signatures of the fns whose bodies it leaves out)
                let body_path = out_dir.join(format!("{}.bodies", crates[i].name).as_str());
                // (a check's: with the bodies earlier checks needed kept, BodyRecord::with_kept, as check_one reads it)
                let keeps_path = bodies::check_keeps_path(out_dir, &crates[i].name);
                let stable = !checking && stable_binary(&crates[i], &deps, &self.opts);
                let body_bytes = (!stable && !self.opts.no_cache && bodies::enabled()).then(|| {
                    let mut b = std::fs::read(body_path.as_path()).unwrap_or_default();
                    if checking && !b.is_empty() {
                        b.extend(std::fs::read(keeps_path.as_path()).unwrap_or_default());
                    }
                    b
                });
                let reach_key = (!self.opts.no_cache).then(|| reach_key(&self.cid, &deps, crates, &item_keys, body_bytes.as_deref(), trait_fns, stable));
                // (a kept reach found from words that cover own's is the reach; else one is found from its words and
                // own's (from own's alone where it has many own has not: what was written and taken away))
                let cur = ReachWords::of(&crates[i], own, &deps, crates);
                let stored = reach_key.as_deref().and_then(|key| match pre_reach[i].take() {
                    Some(kept) => kept.filter(|(k, _, _)| k == key).map(|(_, words, reach)| (words, reach)),
                    None => read_reach(reach_file.as_path(), key, &deps),
                });
                let (words, mut kept, extended) = match stored {
                    Some((words, kept)) if words.covers(&cur) => (words, Some(kept), false),
                    Some((mut words, previous)) if words.beyond(&cur) <= 256 => {
                        let local = words.additions_are_local(&cur, |word, mask| {
                            if !previous.watch.is_empty() { return previous.excludes(word, mask); }
                            let find = memchr::memmem::Finder::new(word.as_bytes());
                            deps.iter().all(|&j| dep_v[j].as_ref().is_some_and(|(t, _)| find.find(t.as_bytes()).is_none()))
                        });
                        // Keep the same accumulated words and eviction policy
                        // as a full recomputation, including for verification.
                        words.extend(&cur);
                        (words, local.then_some(previous), local)
                    }
                    _ => (cur, None, false),
                };
                for full in [false, true] {
                    let full = full || kept.is_none() || verify_reach;
                    for &j in &deps {
                        if dep_items[j].is_none() || full && !whole_items[j] {
                            let (items, whole) = match pre_items[j].take() {
                                Some(x) if !full || x.1 => x,
                                _ => dep_stub_items(self.opts.no_cache, out_dir, &crates[j].name, &dep_v[j].as_ref().unwrap().0, item_keys[j].as_deref().unwrap(), full),
                            };
                            dep_items[j] = Some(items);
                            whole_items[j] = whole;
                        }
                    }
                    // (a kept reach names items its interfaces have: else it is made again, from the whole items)
                    if kept.as_ref().is_some_and(|r: &Reach| r.full.iter().any(|&(j, k, _)| dep_items[j].as_ref().is_none_or(|v| k >= v.len()))) {
                        kept = None;
                        continue;
                    }
                    break;
                }
                let made = kept.is_none() || verify_reach;
                let reach = if made {
                    let sig = match &body_bytes {
                        Some(b) if !b.is_empty() => {
                            let mut rec = bodies::BodyRecord::read(body_path.as_path());
                            if checking {
                                rec = rec.with_kept(&bodies::BodyRecord::read(keeps_path.as_path()));
                            }
                            self.sig_only_items(out_dir, crates, &deps, &dep_v, &dep_items, &rec)
                        }
                        _ => None,
                    };
                    let hashed = |r: Vec<(usize, usize)>| -> Vec<(usize, usize, Key)> {
                        r.into_iter().map(|(j, k)| (j, k, dep_items[j].as_ref().unwrap()[k].hash)).collect()
                    };
                    let mut watch = String::new();
                    let full = hashed(reach_by_name(&crates[i], &words, &deps, crates, &dep_items, None, trait_fns, stable.then_some(&mut watch)));
                    let part = sig.map(|sig| reach_by_name(&crates[i], &words, &deps, crates, &dep_items, Some(&sig), trait_fns, None));
                    if verify_reach && let Some(part) = &part {
                        let full: FxSet<(usize, usize)> = full.iter().map(|&(j, k, _)| (j, k)).collect();
                        if part.iter().any(|x| !full.contains(x)) {
                            panic!("internal: the reach of crate `{}` without the bodies left out is not within its reach", crates[i].name);
                        }
                    }
                    if std::env::var_os("ZUSTC_DEBUG_REACH").is_some() {
                        eprintln!("reach {}: {} items, {} without the bodies left out", crates[i].name, full.len(), part.as_ref().map_or(full.len(), Vec::len));
                    }
                    Reach { watch, full, part }
                } else {
                    kept.clone().unwrap()
                };
                let fp2 = self.precise_fp(&crates[i], own, own_map, &deps, crates, &loaded, &dep_v, &reach.full, paths[i], out_s);
                if verify_reach && kept.as_ref().is_some_and(|k| *k != reach) {
                    panic!("internal: the kept reach of crate `{}` differs from its own", crates[i].name);
                }
                if (kept.is_none() || extended) && let Some(key) = &reach_key {
                    write_reach(reach_file.as_path(), key, &words, &deps, &reach);
                }
                let reached: Vec<(usize, usize)> = reach.full.iter().map(|&(j, k, _)| (j, k)).collect();
                let p2 = out_dir.join(format!("{}.fp2", crates[i].name).as_str());
                let op = out_dir.join(format!("{}.o", crates[i].name).as_str());
                // (a check: one an earlier check found nothing in, with this same used interface (<name>.chk2, as
                // the .fp2 of a build), finds nothing now. Its .chk takes the fingerprint it has now)
                if checked_before && std::fs::read_to_string(out_dir.join(format!("{}.chk2", crates[i].name).as_str()).as_path()).is_ok_and(|old| old == fp2) {
                    let _ = crate::fsw::write(out_dir.join(format!("{}.chk", crates[i].name).as_str()), &fp);
                    if self.opts.time {
                        eprintln!("  {:<12} fresh (checked, used interface unchanged)", crates[i].name);
                    }
                    continue;
                }
                if !self.opts.no_cache && self.ws_diags.is_none() && op.exists() && std::fs::read_to_string(p2.as_path()).is_ok_and(|old| old == fp2) {
                    let _ = crate::fsw::write(out_dir.join(format!("{}.fp", crates[i].name).as_str()), &fp);
                    if self.opts.time {
                        eprintln!("  {:<12} fresh (used interface unchanged)", crates[i].name);
                    }
                    rep.crates.push((crates[i].name.clone(), BuildReport::default()));
                    continue;
                }
                if !self.opts.no_cache && !checking && !wasm && !crates[i].lib
                    && !crates[i].shared && !own_map.volatile && own.len() <= 256 * 1024
                    && own.contains(if self.opts.opt { "format" } else { "print" })
                    && messages::update(&op, own, &fp, Some(&fp2), |old| {
                        let prior = messages::previous_map(old, own, own_map);
                        self.precise_fp(&crates[i], old, &prior, &deps, crates, &loaded, &dep_v, &reach.full, paths[i], out_s)
                    }).is_some()
                {
                    if self.opts.time {
                        eprintln!("  {:<12} updated message data", crates[i].name);
                    }
                    changed[i] = true;
                    rep.objects_written += 1;
                    rep.crates.push((crates[i].name.clone(), BuildReport::default()));
                    continue;
                }
                if !self.opts.no_cache && !checking && !self.opts.opt && !wasm && !crates[i].lib && !crates[i].shared && !crates[i].test && !self.opts.test
                    && docs::update(&op, own, own_map, &fp, &fp2, |old, prior| {
                        self.precise_fp(&crates[i], old, prior, &deps, crates, &loaded, &dep_v, &reach.full, paths[i], out_s)
                    }).is_some()
                {
                    if self.opts.time {
                        eprintln!("  {:<12} updated source map for documentation", crates[i].name);
                    }
                    changed[i] = true;
                    rep.objects_written += 1;
                    rep.crates.push((crates[i].name.clone(), BuildReport::default()));
                    continue;
                }
                fp2s.push((i, fp2));
                // (ZUSTC_REACH_EVERY_BODY=1: the whole reach, also where bodies are left out)
                reach_of[i] = Some((reached, reach.part.filter(|_| std::env::var_os("ZUSTC_REACH_EVERY_BODY").is_none())));
                keep.push((i, fp));
            }
            stale = keep;
            dep_items_all = dep_items;
            if self.opts.time {
                eprintln!("  {:<12} {:>8.2} ms", "(fp2)", (now_ns() - t3) as f64 / 1e6);
            }
        }
        // Warm interfaces are cheap to read together. For a cold parallel
        // build, schedule missing interfaces beside compilation instead of
        // making the parent prepare the entire dependency graph up front.
        self.ws_rmeta.clear();
        let mut interfaces = Vec::new();
        let mut pending = vec![];
        let mut par = self.opts.jobs.min(stale.len()).max(1);
        if std::env::var_os("ZUSTC_RMETA").is_some_and(|v| v != "0") {
            let t = now_ns();
            self.ws_rmeta = vec![None; crates.len()];
            pending = vec![false; crates.len()];
            for &(i, _) in &stale {
                for j in all_deps(i) {
                    pending[j] = true;
                }
            }
            interfaces.extend(order.iter().copied().filter(|&i| pending[i]));
            let cold = !checking && self.opts.jobs > 1 && single_threaded()
                && interfaces.iter().any(|&j| self.opts.no_cache || !out_dir.join(format!("{}.rmeta", crates[j].name)).is_file());
            if cold {
                par = self.opts.jobs.min(stale.len() + interfaces.len());
            } else {
                self.ws_rmetas(crates, &own_v, &dep_v, &interfaces, &all_deps, out_dir)?;
                interfaces.clear();
                if self.opts.time {
                    eprintln!("  {:<12} {:>8.2} ms", "(rmeta)", (now_ns() - t) as f64 / 1e6);
                }
            }
        }
        // (crates use only each other's sources (not the .o), so the stale ones are forked and compiled concurrently)
        // (a check (check_workspace): here, one after another, each crate's errors kept)
        // (an error in a dependency's lines that an earlier crate reported, as it is: once)
        if checking {
            let mut seen: FxSet<String> = FxSet::default();
            let mut is_stale = vec![false; crates.len()];
            let mut fp_of: Vec<Option<&str>> = vec![None; crates.len()];
            for (i, fp) in &stale {
                is_stale[*i] = true;
                fp_of[*i] = Some(fp);
            }
            let failed: Vec<bool> = prep_err.iter().map(Option::is_some).collect();
            // (the crates to check, each from the sources prepared above alone: forked and checked concurrently, as a
            // build compiles them, and their errors taken in order below. Not for an editor's check, whose session
            // keeps what each check records)
            let todo: Vec<usize> = order.iter().copied()
                .filter(|&i| wanted(i) && is_stale[i] && prep_err[i].is_none() && !all_deps(i).iter().any(|&j| failed[j]))
                .collect();
            let mut checked: Vec<Option<Vec<String>>> = vec![None; crates.len()];
            let par = self.opts.jobs.min(todo.len()).max(1);
            // (not in a process of more threads than this one: a lock another holds, an interner's, would stay held in
            // the children (single_threaded))
            if par > 1 && !self.record_types && self.ws_only.is_none() && self.ws_overlay.is_empty() && single_threaded() {
                let inner = (self.opts.jobs / par).max(1);
                // Refill slots as workers finish. A large dependency can
                // still be running when its dependent starts checking.
                let mut todo = todo.into_iter();
                let mut kids: Vec<(usize, i32, i32)> = vec![];
                loop {
                    while kids.len() < par {
                        let Some(i) = todo.next() else { break };
                        let mut fds = [0i32; 2];
                        // SAFETY: fds is 2 ints
                        if unsafe { c_pipe(fds.as_mut_ptr()) } != 0 {
                            continue;
                        }
                        let pid = fork_counted();
                        if pid == 0 {
                            unsafe { c_close(fds[0]) };
                            self.opts.jobs = inner;
                            let d = self.check_one(crates, &own_v, &dep_v, (&dep_items_all, reach_of[i].as_ref().map(|(full, part)| (full.as_slice(), part.as_deref()))), i, &all_deps(i), out_dir);
                            let mut buf = vec![0u8];
                            pack_diagnostics(&mut buf, &d);
                            write_all(fds[1], &buf);
                            unsafe { c_close(fds[1]) };
                            unsafe { c_exit(0) };
                        }
                        unsafe { c_close(fds[1]) };
                        if pid < 0 {
                            unsafe { c_close(fds[0]) };
                            continue;
                        }
                        kids.push((i, pid, fds[0]));
                    }
                    if kids.is_empty() { break; }
                    let next = if kids.len() > 1 && !todo.as_slice().is_empty() { ready_worker(&kids) } else { 0 };
                    let (i, pid, fd) = kids.swap_remove(next);
                    let data = read_all(fd);
                    unsafe { c_close(fd) };
                    wait_child(pid);
                    // A failed worker leaves the crate for the parent.
                    checked[i] = data.strip_prefix(&[0]).and_then(unpack_diagnostics);
                }
            }
            for &i in &order {
                if !wanted(i) {
                    continue;
                }
                let name = crates[i].name.clone();
                let r = if let Some(e) = prep_err[i].take() {
                    CrateCheck { name, errors: vec![e], blocked_by: None }
                } else if let Some(j) = all_deps(i).into_iter().find(|&j| failed[j]) {
                    CrateCheck { name, errors: vec![], blocked_by: Some(crates[j].name.clone()) }
                } else if let Some(mut errors) = replayed.remove(&i) {
                    errors.retain(|e| seen.insert(e.clone()));
                    CrateCheck { name, errors, blocked_by: None }
                } else if is_stale[i] {
                    let mut d = match checked[i].take() {
                        Some(d) => d,
                        None => self.check_one(crates, &own_v, &dep_v, (&dep_items_all, reach_of[i].as_ref().map(|(full, part)| (full.as_slice(), part.as_deref()))), i, &all_deps(i), out_dir),
                    };
                    // Save the crate's complete diagnostics before deduplicating
                    // them against the other crates selected in this invocation.
                    if let Some(fp) = fp_of[i].filter(|_| !d.is_empty() && checked_before) {
                        let key = failed_check_key(fp, out_s, &all_deps(i), &text_keys);
                        write_failed_check(&out_dir.join(format!("{}.chk", name).as_str()), key, &d);
                    }
                    if let Some(fp) = fp_of[i].filter(|_| d.is_empty() && checked_before) {
                        let _ = crate::fsw::write(out_dir.join(format!("{}.chk", crates[i].name).as_str()).as_path(), fp);
                        if let Some(key) = discarded_keys[i] {
                            let _ = crate::fsw::write(out_dir.join(format!("{name}.check-discarded")), key.to_le_bytes());
                        }
                        if let Some((_, fp2)) = fp2s.iter().find(|(j, _)| *j == i) {
                            let _ = crate::fsw::write(out_dir.join(format!("{}.chk2", crates[i].name).as_str()).as_path(), fp2);
                        }
                    }
                    d.retain(|e| seen.insert(e.clone()));
                    CrateCheck { name, errors: d, blocked_by: None }
                } else {
                    // (fresh from an earlier check that found no error in it: <name>.chk)
                    CrateCheck { name, errors: vec![], blocked_by: None }
                };
                if let Some(w) = self.ws_diags.as_mut() {
                    w.push(r);
                }
            }
            // (the caches read for a check that did not take them)
            for (_, h) in self.ws_cache_reads.drain(..) {
                let _ = h.join();
            }
            // (the crates' texts and items: freed on a thread of their own, or by the exit that follows)
            let held = (loaded, own_v, dep_v, dep_items_all, reach_of);
            if self.opts.exits_after {
                std::mem::forget(held);
            } else {
                crate::session::drop_aside(held);
            }
            return Ok(rep);
        }
        let input_for = |i| message_input.filter(|_| Some(&i) == order.last());
        let mut results: Vec<Option<R<(BuildReport, bool, u64)>>> = vec![None; stale.len()];
        // (forked only from a process of one thread (single_threaded))
        if par > 1 && single_threaded() {
            let inner = (self.opts.jobs / par).max(1);
            let pipelined = !interfaces.is_empty();
            let mut ready = Vec::new();
            if pipelined {
                // Prefer interfaces so a dependent can start as soon as its
                // own inputs are ready, even while their objects are compiling.
                for &j in &interfaces {
                    ready.push((WorkspaceJob::Interface(j), all_deps(j)));
                }
                for (k, &(i, _)) in stale.iter().enumerate() {
                    ready.push((WorkspaceJob::Compile(k), all_deps(i)));
                }
            }
            // For short builds, let the second batch inherit the entire first
            // batch's cache. With more work, refill slots as workers finish.
            // Keep result slots in their original order for diagnostics.
            // A proc-macro crate here is just a stub. Its worker has
            // already been built. Let the next crate use that slot as
            // soon as the stub finishes, even in a short second batch.
            let refill = pipelined || seed.is_some() || stale.len() > par.saturating_mul(2)
                || stale.len() > par && stale.iter().any(|(i, _)| crates[*i].proc_macro.is_some());
            // Only reorder a long host queue with all inputs ready.
            // Keep the original indices for inherited caches, errors and linking.
            let order = (seed.is_some() && !pipelined && stale.len() > par.saturating_mul(2)).then(|| {
                host_build_order(stale.len(), |k| {
                    let i = stale[k].0;
                    let bytes = own_v[i].as_ref().map_or(0, |(src, _)| src.len());
                    let items = reach_of[i].as_ref().map_or(0, |(full, _)| full.len());
                    (bytes, items)
                })
            });
            let mut builds = (0..stale.len()).map(|k| order.as_ref().map_or(k, |o| o[k]));
            let mut kids = Vec::new();
            let mut failed = None;
            loop {
                // A host build can outlast the speculative target libraries.
                // Borrow their jobs at the next refill, leaving the session's
                // own limits and the result order unchanged.
                let released = seed.as_mut().map_or(0, WorkspaceSeed::released);
                let limit = par.saturating_add(released / inner);
                while kids.len() < limit && failed.is_none() {
                    let job = if pipelined {
                        let Some(at) = ready.iter().position(|(_, deps)| deps.iter().all(|&j| !pending[j])) else { break };
                        ready.remove(at).0
                    } else {
                        let Some(k) = builds.next() else { break };
                        WorkspaceJob::Compile(k)
                    };
                    let mut fds = [0i32; 2];
                    // SAFETY: fds is 2 ints. Retry locally if a worker cannot start.
                    let pipe = unsafe { c_pipe(fds.as_mut_ptr()) } == 0;
                    let pid = if pipe { fork_counted() } else { -1 };
                    if pid == 0 {
                        let _exit = ChildExit;
                        unsafe { c_close(fds[0]) };
                        let k = match job {
                            WorkspaceJob::Compile(k) => k,
                            WorkspaceJob::Interface(j) => {
                                let mut buf = vec![];
                                if self.ws_rmetas(crates, &own_v, &dep_v, &[j], &all_deps, out_dir).is_ok() {
                                    if let Some(meta) = &self.ws_rmeta[j] {
                                        buf = meta.to_bytes();
                                    } else {
                                        buf.push(0);
                                    }
                                }
                                write_all(fds[1], &buf);
                                unsafe { c_close(fds[1]); c_exit(0) };
                            }
                        };
                        self.opts.jobs = inner;
                        let (i, fp) = (stale[k].0, stale[k].1.clone());
                        self.fresh.clear();
                        let r = self.build_one(crates, &own_v, &dep_v, (&dep_items_all, reach_of[i].as_ref().map(|(full, part)| (full.as_slice(), part.as_deref()))), i, &all_deps(i), input_for(i), &fp, out_dir);
                        let mut buf = vec![];
                        match r {
                            Ok((rp, ch, ns)) => {
                                buf.push(0);
                                buf.push(ch as u8);
                                for v in [rp.fns_compiled as u64, rp.fns_hit as u64, rp.items_parsed as u64, rp.object_bytes as u64, ns, rp.bodies_dropped as u64, rp.bodies_retried as u64] {
                                    crate::build_cache::put_uv(&mut buf, v);
                                }
                                // (also return the cache entries made (summaries, fns' machine code): crates in later batches inherit them through fork and use them.
                                //  the prelude's monomorphizations and the summaries of the dependency crates' items are the same across many crates)
                                for &k in &self.fresh {
                                    if let Some(v) = self.mem.get(&k) {
                                        buf.extend_from_slice(&(k as u64).to_le_bytes());
                                        buf.extend_from_slice(&((k >> 64) as u64).to_le_bytes());
                                        crate::build_cache::put_uv(&mut buf, v.len() as u64);
                                        buf.extend_from_slice(v);
                                    }
                                }
                            }
                            Err(e) => {
                                buf.push(1);
                                buf.extend_from_slice(e.as_bytes());
                            }
                        }
                        write_all(fds[1], &buf);
                        unsafe { c_close(fds[1]) };
                        unsafe { c_exit(0) };
                    }
                    if pipe { unsafe { c_close(fds[1]) }; }
                    if pid < 0 {
                        if pipe { unsafe { c_close(fds[0]) }; }
                        if let WorkspaceJob::Interface(j) = job {
                            failed = self.ws_rmetas(crates, &own_v, &dep_v, &[j], &all_deps, out_dir).err();
                            pending[j] = false;
                        }
                        continue;
                    }
                    kids.push((job, pid, fds[0]));
                }
                if kids.is_empty() { break; }
                let count = if refill { 1 } else { kids.len() };
                for _ in 0..count {
                    let at = if refill && kids.len() > 1 { ready_worker(&kids) } else { 0 };
                    let (job, pid, fd) = kids.remove(at);
                    let d = read_all(fd);
                    unsafe { c_close(fd) };
                    wait_child(pid);
                    let k = match job {
                        WorkspaceJob::Compile(k) => k,
                        WorkspaceJob::Interface(j) => {
                            // One zero denotes an unavailable interface. Retry a
                            // failed worker here and drain siblings before returning.
                            if d != [0] && failed.is_none() {
                                if let Some(meta) = crate::prep::Rmeta::from_bytes(&d) {
                                    self.ws_rmeta[j] = Some(std::sync::Arc::new(meta));
                                } else {
                                    failed = self.ws_rmetas(crates, &own_v, &dep_v, &[j], &all_deps, out_dir).err();
                                }
                            }
                            pending[j] = false;
                            continue;
                        }
                    };
                    let mut r = crate::build_cache::Rd { d: &d, pos: 0 };
                    results[k] = match r.u8() {
                        Some(0) => {
                            let ch = r.u8().unwrap_or(1) != 0;
                            let mut v = [0u64; 7];
                            for x in v.iter_mut() {
                                *x = r.uv().unwrap_or(0);
                            }
                            let rp = BuildReport { fns_compiled: v[0] as usize, fns_hit: v[1] as usize, items_parsed: v[2] as usize, object_bytes: v[3] as usize, linked: false, bodies_dropped: v[5] as usize, bodies_retried: v[6] != 0 };
                            while r.pos < d.len() {
                                let (Some(lo), Some(hi), Some(n)) = (r.u64(), r.u64(), r.uv()) else { break };
                                let Some(body) = r.take(n as usize) else { break };
                                let k = (lo as u128) | ((hi as u128) << 64);
                                if !self.mem.contains_key(&k) {
                                    self.mem.insert(k, body.to_vec());
                                }
                            }
                            Some(Ok((rp, ch, v[4])))
                        }
                        Some(_) => Some(Err(String::from_utf8_lossy(&d[1..]).into_owned())),
                        // (the child crashed: once more here (if it is an error, that comes out))
                        None => None,
                    };
                }
            }
            if let Some(e) = failed { return Err(e); }
            debug_assert!(ready.is_empty());
        } else if !interfaces.is_empty() {
            self.ws_rmetas(crates, &own_v, &dep_v, &interfaces, &all_deps, out_dir)?;
        }
        for k in 0..stale.len() {
            let (i, fp) = (stale[k].0, stale[k].1.clone());
            let r = match results[k].take() {
                Some(r) => r,
                None => self.build_one(crates, &own_v, &dep_v, (&dep_items_all, reach_of[i].as_ref().map(|(full, part)| (full.as_slice(), part.as_deref()))), i, &all_deps(i), input_for(i), &fp, out_dir),
            };
            let (r, ch, ns) = match r {
                Ok(r) => r,
                Err(e) => {
                    if let Some(result) = failure_inputs && stamped && e.starts_with("crate `") {
                        let mut inputs = WorkspaceInputs { files: vec![], env: env_reads };
                        for (_, map) in loaded.iter().flatten() {
                            inputs.add_source_map(map);
                        }
                        inputs.files.extend(crates.iter().flat_map(|c| c.native_archives.iter()).cloned());
                        *result = Some(inputs);
                    }
                    // (the crates' texts and items, as a check's above: not freed here before the error is shown)
                    let held = (loaded, own_v, dep_v, dep_items_all, reach_of);
                    if self.opts.exits_after {
                        std::mem::forget(held);
                    } else {
                        crate::session::drop_aside(held);
                    }
                    return Err(e);
                }
            };
            if !self.opts.no_cache {
                if let Some((_, f2)) = fp2s.iter().find(|x| x.0 == i) {
                    let _ = crate::fsw::write(out_dir.join(format!("{}.fp2", crates[i].name).as_str()), f2);
                }
            }
            changed[i] = ch;
            if ch {
                rep.objects_written += 1;
            }
            if self.opts.time {
                let bodies = match (r.bodies_dropped, r.bodies_retried) {
                    (_, true) => ", built again with every dependency body".to_string(),
                    (0, _) => String::new(),
                    (n, _) => format!(", {n} dependency bodies left out"),
                };
                eprintln!("  {:<12} {:>8.2} ms  {} fns compiled, {} hit, {} items parsed{bodies}{}", crates[i].name, ns as f64 / 1e6, r.fns_compiled, r.fns_hit, r.items_parsed, if ch { "" } else { " (object unchanged)" });
            }
            rep.crates.push((crates[i].name.clone(), r));
        }
        self.link_workspace(crates, &order, out_dir, module_writer, &changed, &all_deps, &mut rep)?;
        // (the crates of registry packages built here, for other projects: put in the store under their
        //  fingerprints, then the store kept within its budget)
        if let Some(st) = self.opts.store.as_ref().filter(|_| !self.opts.no_cache && self.ws_diags.is_none()) {
            for c in crates.iter().filter(|c| c.shared && c.proc_macro.is_none()) {
                if let Ok(fp) = std::fs::read_to_string(out_dir.join(format!("{}.fp", c.name).as_str())) {
                    if st.put(&store_key(&fp), out_dir, &c.name) {
                        rep.stored += 1;
                    }
                }
            }
            if rep.stored > 0 {
                st.gc(st.max);
            }
        }
        if stamped {
            let check_inputs = check_fps.as_deref().map(|fps| (fps, discarded_keys.as_slice()));
            self.write_ws_stamp(crates, &order, out_dir, wasm, &loaded, &env_reads, loaded_at, check_inputs);
        }
        self.drop_ctx();
        self.finish_writes();
        if self.opts.time {
            eprintln!("  {:<12} {:>8.2} ms", "total", (now_ns() - t0) as f64 / 1e6);
        }
        Ok(rep)
    }

    fn link_workspace(&self, crates: &[CrateSpec], order: &[usize], out_dir: &std::path::Path,
        module_writer: Option<ModuleWriter>, changed: &[bool], all_deps: &impl Fn(usize) -> Vec<usize>, rep: &mut WsReport,
    ) -> R<()> {
        let wasm = module_writer.is_some();
        for &i in order {
            let c = &crates[i];
            if !c.produces_linked_output(wasm) {
                continue;
            }
            let deps = all_deps(i);
            // A native archive that uses another crate's archive must precede it.
            let archives: Vec<_> = std::iter::once(i).chain(deps.iter().rev().copied())
                .flat_map(|j| crates[j].native_archives.iter().map(|p| p.as_path())).collect();
            let exe_name = c.exe.as_deref().unwrap_or(c.name.as_str());
            let exe = match module_writer {
                Some(_) => out_dir.join(format!("{exe_name}.wasm").as_str()),
                None => out_dir.join(exe_name),
            };
            // (what this executable is linked from: the linker, the crates' names and objects' sizes and times, kept
            //  next to it. An unchanged object is not enough when another bin crate wrote this executable last (`exe=`
            //  moved between crates), and an object written again is linked again (a `--no-cache` build, also one that
            //  stopped before its links). Not the crates' fingerprints: an edit whose object came out the same, a doc
            //  comment or a derive's expansion of it, links the same executable again)
            let mut stamp = format!("linker {:?} {:?}\n", self.opts.linker, self.opts.target);
            if wasm {
                use std::fmt::Write;
                let _ = writeln!(stamp, "wasm {} {}", self.opts.module_archive_linker.is_some(), self.opts.component_module_writer.is_some());
            }
            for j in std::iter::once(i).chain(deps.iter().copied()) {
                stamp.push_str(&crates[j].name);
                if let Ok(m) = std::fs::metadata(out_dir.join(format!("{}.o", crates[j].name).as_str())) {
                    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
                    stamp.push_str(&format!(" {} {t}", m.len()));
                }
                stamp.push('\n');
            }
            for archive in &archives {
                use std::fmt::Write;
                let _ = writeln!(stamp, "native {:?} {:?}", archive, file_stat(archive));
            }
            let stamp_path = out_dir.join(format!("{exe_name}.linked").as_str());
            // (and the executable's size and time after the link: one replaced since is linked again)
            let linked = |exe: &std::path::Path| format!("{stamp}exe {:?}\n", file_stat(exe));
            if !changed[i] && !deps.iter().any(|&j| changed[j]) && exe.exists() && std::fs::read_to_string(stamp_path.as_path()).is_ok_and(|s| s == linked(exe.as_path())) {
                continue;
            }
            // (no stamp while linking: a link that fails is tried again, also by a `--no-cache` build that leaves the
            //  fingerprints as they were)
            let _ = std::fs::remove_file(stamp_path.as_path());
            let t1 = now_ns();
            let mut objs: Vec<std::path::PathBuf> = vec![out_dir.join(format!("{}.o", c.name).as_str())];
            objs.extend(deps.iter().map(|&j| out_dir.join(format!("{}.o", crates[j].name).as_str())));
            match module_writer {
                Some(w) => {
                    let mut parts = vec![];
                    for o in &objs {
                        let d = std::fs::read(o).map_err(|e| format!("{}: {e}", o.display()))?;
                        parts.push(read_parts(&d).ok_or_else(|| format!("{}: not the parts of a wasm32 module (built for another target?)", o.display()))?);
                    }
                    let mut parts = merge_parts(parts)?;
                    if c.lib {
                        wasm_library_panic_data(&mut parts.datas);
                    }
                    if !archives.is_empty() {
                        let link = self.opts.module_archive_linker.ok_or("wasm32: this backend cannot link static archives")?;
                        link(&mut parts.funcs, &parts.datas, &parts.used, &archives)?;
                    }
                    retain_wasm_exports(&mut parts.funcs, &mut parts.datas);
                    let w = self.opts.component_module_writer.filter(|_| parts.sections.iter().any(|(name, _)| {
                        name == "component-type" || name.starts_with("component-type:") || name == "__wasm_bindgen_unstable"
                    })).unwrap_or(w);
                    let mut m = w(&parts.funcs, &parts.datas)?;
                    append_wasm_sections(&mut m, parts.sections);
                    crate::fsw::write(exe.as_path(), m).map_err(|e| format!("{}: {e}", exe.display()))?;
                }
                None => {
                    let refs: Vec<_> = objs.iter().map(|p| p.as_path()).chain(archives).collect();
                    self.opts.link(&refs, exe.as_path())?;
                }
            }
            let _ = crate::fsw::write(stamp_path.as_path(), linked(exe.as_path()));
            rep.linked += 1;
            if self.opts.time {
                eprintln!("  {:<12} {:>8.2} ms  link {} objects", format!("link {}", c.name), (now_ns() - t1) as f64 / 1e6, objs.len());
            }
        }
        Ok(())
    }
}


/// The native libraries of the program's `#[link(name = "x")]` extern blocks: `lib<x>.a` in a `-L` directory, else
/// `-lx` (passed to the linker as is). Only items that start with the attribute are read
fn native_libs(src: &str, items: &[SrcItem], dirs: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    let mut out: Vec<std::path::PathBuf> = vec![];
    for it in items {
        let Some(t) = src.get(it.start..it.end) else { continue };
        let mut rest = t;
        while let Some(r) = rest.trim_start().strip_prefix("#[") {
            let Some(e) = r.find(']') else { break };
            let attr = &r[..e];
            rest = &r[e + 1..];
            let Some(args) = attr.trim().strip_prefix("link").map(str::trim_start).and_then(|a| a.strip_prefix('(')) else { continue };
            let Some(n) = args.find("name") else { continue };
            let v = args[n + 4..].trim_start();
            let Some(v) = v.strip_prefix('=').map(str::trim_start).and_then(|v| v.strip_prefix('"')) else { continue };
            let Some(q) = v.find('"') else { continue };
            let name = &v[..q];
            let a = format!("lib{name}.a");
            let lib = dirs.iter().map(|d| d.join(&a)).find(|p| p.is_file()).unwrap_or_else(|| format!("-l{name}").into());
            if !out.contains(&lib) {
                out.push(lib);
            }
        }
    }
    out
}

/// Whether the path `f` is in the directory `dir` (or is it), by their bytes: a path the loading made by joining to the
/// directory, as the crate's variables name it
fn path_under(f: &[u8], dir: &str) -> bool {
    let d = dir.trim_end_matches('/').as_bytes();
    !d.is_empty() && f.starts_with(d) && f.get(d.len()).is_none_or(|&b| b == b'/')
}

/// Only a whole lint level can require retaining the unexpanded
/// source for lint checks. Attributes and identifiers such as
/// serde's deny_unknown_fields must not invalidate an unrelated
/// diagnostic or field edit. Treat non-ASCII boundaries conservatively.
fn may_deny_lint(text: &str) -> bool {
    let b = text.as_bytes();
    let boundary = |c: &u8| !c.is_ascii_alphanumeric() && *c != b'_';
    ["deny", "forbid"].iter().any(|level| {
        memchr::memmem::find_iter(b, level.as_bytes()).any(|i| {
            (i == 0 || boundary(&b[i - 1])) && b.get(i + level.len()).is_none_or(boundary)
        })
    })
}

#[test]
fn lint_levels_are_whole_identifiers() {
    for s in ["deny(unused)", "#![forbid (unsafe_code)]", "#[cfg_attr(test, deny/*...*/(dead_code))]", "mod x {} deny"] {
        assert!(may_deny_lint(s), "{s}");
    }
    assert!(!may_deny_lint("#[serde(deny_unknown_fields)] struct T; fn forbidden() {} fn not_deny() {}"));
}

/// The key of a crate's loading (`<crate>.load`): the compiler's (`cid`), the crate's, its configuration and what it
/// read (cached_load)
fn load_key(cid: Key, c: &CrateSpec, cfg: &crate::cfg::CfgSet, inputs: &WorkspaceInputs) -> Key {
    let mut h = KeyHasher::new();
    h.add("crate load 3");
    h.add(&cid);
    h.add(c);
    h.add(cfg);
    // (a crate whose sources do not change (a registry package, CrateSpec::shared): the files in its package's directory
    // by their paths, as cargo takes such a package: its id says what they are, and a crate of hundreds of files
    // (tokio) is not looked at file by file at each build. Any other file it read by its state: its build script's
    // OUT_DIR, which a run of the script writes again, a file elsewhere)
    let var = |k: &str| c.env.iter().find(|(n, _)| n == k).map(|(_, d)| std::path::Path::new(d.as_str()));
    match (c.shared, var("CARGO_MANIFEST_DIR")) {
        (true, Some(pkg)) => {
            let (pkg, out) = (pkg.as_os_str().to_str().unwrap_or_default(), var("OUT_DIR").and_then(|d| d.to_str()));
            inputs.hash_into_with(&mut h, |f| {
                let f = f.as_os_str().as_encoded_bytes();
                !path_under(f, pkg) || out.is_some_and(|d| path_under(f, d))
            });
        }
        _ => inputs.hash_into(&mut h),
    }
    h.finish()
}

/// A crate's loading as write_load_cache kept it: (text, map, the variables it read with their values now, the facts of
/// the text as loaded (TextFacts: with `wrap` or not, not a test's)), when nothing it read has changed (load_key). None
/// otherwise, and the crate is loaded again
/// (with `wrap`, the text comes in `pub mod <wrap> { .. }`, made in the buffer it was read into: a dependency's
///  megabytes are copied once, not again to decode them and to wrap them)
fn cached_load(
    cid: Key, path: &std::path::Path, c: &CrateSpec, cfg: &crate::cfg::CfgSet, wrap: Option<&str>,
) -> Option<(String, crate::srcmap::SrcMap, Vec<(String, Option<String>)>, Option<TextFacts>)> {
    let mut bytes = std::fs::read(path).ok()?;
    let nl = bytes.iter().position(|&b| b == b'\n')?;
    let head = std::str::from_utf8(&bytes[..nl]).ok()?;
    let mut words = head.split(' ');
    let (Some("zload2"), Some(key), Some(len), Some(facts), None) = (words.next(), words.next(), words.next(), words.next(), words.next()) else { return None };
    let facts = if facts == "-" { None } else { Some(TextFacts::of_word(facts)?) };
    let len: usize = len.parse().ok()?;
    let listing = std::str::from_utf8(bytes.get(nl + 1..nl + 1 + len)?).ok()?;
    let mut inputs = WorkspaceInputs::default();
    for l in listing.lines() {
        match l.split_once(' ') {
            Some(("f", p)) => inputs.files.push(p.into()),
            Some(("e", k)) => inputs.env.push((k.to_string(), std::env::var(k).ok())),
            _ => return None,
        }
    }
    if key_hex(load_key(cid, c, cfg, &inputs)) != key {
        return None;
    }
    let base = nl + 1 + len;
    let (text, map) = crate::srcmap::SrcMap::decode_in(&bytes[base..])?;
    let (a, e) = (base + text.start, base + text.end);
    bytes.truncate(e);
    match wrap {
        Some(name) => {
            let open = format!("pub mod {name} {{ ");
            if open.len() <= a {
                bytes[a - open.len()..a].copy_from_slice(open.as_bytes());
                bytes.drain(..a - open.len());
            } else {
                bytes.splice(..a, open.bytes());
            }
            bytes.extend_from_slice(b"\n}\n");
        }
        None => drop(bytes.drain(..a)),
    }
    Some((String::from_utf8(bytes).ok()?, map, inputs.env, facts))
}

/// Assemble a validated instruction stream without a compiler prologue.
/// Only relocations for explicit sym operands can leave the function.
fn assemble_naked(text: &str, symbols: &[String]) -> R<(Vec<u8>, Vec<crate::ir::Reloc>)> {
    use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget};
    use std::process::{Command, Stdio};
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static INDEX: AtomicUsize = AtomicUsize::new(0);
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }
    let mut dir = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
    let path = std::env::temp_dir().join(format!("zust-asm-{}-{}", std::process::id(), INDEX.fetch_add(1, Ordering::Relaxed)));
    dir.create(&path).map_err(|e| e.to_string())?;
    let scratch = Scratch(path);
    let output = scratch.0.join("body.o");
    let mut child = Command::new("as").args(["--64", "-o"]).arg(&output).stdin(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("cannot start x86-64 assembler: {e}"))?;
    let write = writeln!(child.stdin.take().unwrap(), ".intel_syntax noprefix\n.text\n{text}");
    let status = child.wait_with_output().map_err(|e| e.to_string())?;
    if !status.status.success() { return Err(String::from_utf8_lossy(&status.stderr).into_owned()); }
    write.map_err(|e| e.to_string())?;
    let bytes = std::fs::read(&output).map_err(|e| e.to_string())?;
    let file = object::read::elf::ElfFile64::<object::LittleEndian>::parse(bytes.as_slice()).map_err(|e| e.to_string())?;
    let section = file.section_by_name(".text").ok_or("missing naked text section")?;
    let mut relocs = Vec::new();
    for (offset, reloc) in section.relocations() {
        let RelocationTarget::Symbol(i) = reloc.target() else { return Err("unsupported naked relocation".into()) };
        let symbol = file.symbol_by_index(i).map_err(|e| e.to_string())?;
        let name = symbol.name().map_err(|e| e.to_string())?;
        let id = name.strip_prefix("__zust_sym_").and_then(|n| n.parse::<usize>().ok())
            .and_then(|i| symbols.get(i)).ok_or_else(|| format!("unresolved assembly symbol `{name}`"))?;
        let object::RelocationFlags::Elf { r_type: object::elf::RelocationType(kind @ (2 | 4)) } = reloc.flags() else { return Err("unsupported naked symbol relocation".into()) };
        relocs.push(crate::ir::Reloc { name: id.clone(), offset: offset as u32, kind, addend: reloc.addend() });
    }
    Ok((section.data().map_err(|e| e.to_string())?.to_vec(), relocs))
}
