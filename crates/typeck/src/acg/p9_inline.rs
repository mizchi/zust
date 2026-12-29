//! Inline expansion of small fns (with `-O`).
//!
//! minclif has no IR and turns instructions straight into machine code. So expansion is done at the syntax tree stage: once the call's arguments have been built up to their ABI form
//! (the copied address for an aggregate passed by value, the destination to write for an sret return value), instead of calling, the callee's body is
//! code-generated into the same FunctionBuilder. The body's parameters are bound to those values instead of func_params, and `return` / the trailing value
//! become a jump to the continuation block (emit_return looks at this). The callee's type inference, variables and drop state are swapped in and then restored.
//!
//! What is expanded is small fns: those that contain no closures or macros, whose body syntax tree is small, and that are not special bodies (drop glue etc.) or
//! panics that report the caller's location (unwrap etc.). A caller that expanded a user fn puts the hash and line of the callee's item into its cache key
//! (session::fn_key). Fns of dependency crates are not expanded (their bodies are not in the interface hash).
//! Inside an expansion, expansion goes one more level deep

use super::*;

/// The bodies of the fns that may be expanded (fn ID → syntax tree)
#[derive(Default)]
pub struct Inline {
    /// Literal positions in the source that are eligible for a data-only
    /// edit. The concrete materializations are per function instance.
    pub editable: std::sync::OnceLock<crate::fxhash::FxMap<(u32, u32), u32>>,
    pub emitted_literals: Mutex<crate::fxhash::FxMap<u32, Vec<(u32, u32, usize)>>>,
    pub literal_offsets: Mutex<Vec<(u32, u32, usize)>>,
    /// Standalone output statements in a native workspace executable. A slot
    /// is recorded only when codegen actually lowers that literal.
    pub messages: crate::fxhash::FxMap<u32, String>,
    /// The (line, function, data index) actually emitted by this compilation.
    pub emitted_messages: Mutex<Vec<(u32, u32, usize)>>,
    /// (line, file offset) of each independent data definition in the object.
    pub message_offsets: Mutex<Vec<(u32, usize)>>,
    pub bodies: crate::fxhash::FxMap<u32, ItemFn>,
    /// For user fns, the item's line and first-column offsets. Prelude fns have none
    pub user_origins: crate::fxhash::FxMap<u32, ItemOrigin>,
    /// The type inference result per callee (instance) (independent of the caller, so done only once)
    pub inferred: Mutex<crate::fxhash::FxMap<u32, Inferred>>,
    /// Check only (check / LSP): the instruction sequence is built but not turned into machine code (an empty Blob is returned)
    pub check_only: bool,
    /// The types of the user's expressions, for an editor (zust-analyzer's hover): when Some, each user fn that is
    /// checked (not a generic one's concrete instance: its placeholder one, which names its parameters) puts here,
    /// under its name, (line from its line base, column, type) at each path, method name and field name it lowers
    /// (also the name of the fn whose line base the lines are from: a closure's are its enclosing fn's)
    pub record: Option<Mutex<crate::fxhash::FxMap<String, (String, Vec<(u32, u32, std::sync::Arc<str>)>)>>>,
}


/// (the expressions inference kept are shared, not cloned: its type records point at them by address, so each
/// expansion of a callee uses the very ones the cache holds, alive as long as the build)
type Inferred = (crate::ast_infer::LetTypes, std::sync::Arc<crate::ast_infer::MacroArgs>, crate::ast_infer::TextTypes);

/// The upper limit on the size of the body syntax tree (the length of its Debug string; the size is usually checked by session as the number of source tokens)
const MAX_BODY: usize = 6000;
/// The upper limit on the number of tokens in an item's source
pub const MAX_TOKENS: usize = 110;
/// The upper limit on the number of expansions in one fn
const MAX_PER_FN: u32 = 400;

/// Whether it has a form that may be expanded (decided from the body syntax tree alone)
pub fn inline_candidate(f: &ItemFn) -> bool {
    if f.attrs.iter().any(|a| a.contains("inline(never)") || a.contains("track_caller") || a.contains("rustc_inherit_overflow_checks")) {
        return false;
    }
    let d = format!("{:?}", f.block);
    d.len() <= MAX_BODY && !d.contains("Closure(") && !d.contains("Macro(") && !d.contains("Item(")
}

impl<'p> Cx<'p> {
    /// Expands target instead of calling it with args (the arguments in ABI form). None if not expanded.
    /// If expanded, Some(return value) (for sret, a None return value: the caller holds the destination to write)
    pub(crate) fn try_inline(&mut self, target: u32, sig: &FnSig, args: &[Value]) -> R<Option<Option<Value>>> {
        if sig.variadic || !self.prog.opt || self.inline_depth >= 2 || self.inlined >= MAX_PER_FN || sig.ret == Ty::Never {
            return Ok(None);
        }
        // A closure's inferred regions belong to its caller. Leave calls that pass
        // such closures to the callee's own region check.
        if !self.hr_lost.is_empty() && sig.params.iter().any(|&ty| {
            matches!(ty, Ty::Struct(id) if self.hr_lost.iter().any(|(closure, _)| *closure == self.prog.base_of(id)))
        }) {
            return Ok(None);
        }
        // Resolving a lifetime inside an associated type binding (e.g.
        // Iterator<Item = Word<'a>>) also needs the callee's region state,
        // even when the trait itself has no lifetime parameters.
        if matches!(sig.ret, Ty::Box(Ty::Dyn(name)) if name.contains('=') && name.contains('\'')) {
            return Ok(None);
        }
        // The callee's region state resolves the trait lifetimes in its result.
        if self.prog.tdb.has_trait_arg_regions && sig.regions.as_deref().is_some_and(|regions| {
            regions.slots.last().is_some_and(|slots| slots.contains(&crate::types::R_DYN_ARGS))
        }) {
            return Ok(None);
        }
        let (body_id, env, fnptr, path_callback, path_captures, closure_param_bounds, closure_bound_calls) = {
            let g = self.insts.lock().unwrap();
            let instance = g.get(target);
            if instance.is_some_and(|i| i.once) { return Ok(None); }
            let body = g.body_of(target);
            (body, g.env(self.prog, target), instance.is_some_and(|i| i.fnptr), g.path_callbacks.contains(&body), g.path_captures.get(&body).cloned().unwrap_or_default(), g.closure_param_bounds.get(&body).cloned(), g.closure_bound_calls.get(&body).cloned())
        };
        let Some(f) = self.inl.bodies.get(&body_id) else { return Ok(None) };
        // A user callback needs its own cleanup list when invoked from
        // the runtime. Inlining into a function without a saved cleanup
        // head would omit the callback's active locals during unwinding.
        if self.cleanup_head.is_none() && self.inl.user_origins.contains_key(&body_id)
            && self.prog.index.contains_key("__exr_cleanup_head") && !self.prog.target.is_wasm()
        {
            return Ok(None);
        }
        // (a fn does not expand itself)
        if body_id == self.root || self.prog.track_caller.contains(&body_id) {
            return Ok(None);
        }
        let flat_adapter = super::flat_adapter_body(self.prog, body_id, sig, f);
        let f = flat_adapter.as_ref().unwrap_or(f);
        let projected_body = super::projected_capture_body(self.prog, body_id, sig, f);
        let f = projected_body.as_ref().unwrap_or(f);
        // A closure body: the captures (name, variable type, by-ref?, offset) are fields of `__env` (same as compile)
        let mut caps: Vec<(String, Ty, bool, u32)> = vec![];
        let (root, base_k) = match self.prog.closures.get(&body_id) {
            // The closure resolves the item lifetime inferred from its
            // consumer. The caller's region context cannot do that here.
            Some(_) if matches!(sig.ret, Ty::Box(Ty::Dyn(name)) if name.contains("'_")) => return Ok(None),
            Some(cd) => {
                if let Some(Ty::Ptr(_, Ty::Struct(sid))) = sig.params.first() {
                    let sd = &self.prog.structs[*sid as usize];
                    for (i, (n, (_, ft, off))) in cd.captures.iter().zip(&sd.fields).enumerate() {
                        let moved = cd.moved.get(i).copied().unwrap_or(false) || cd.projected_field(&sd.args, i).is_some();
                        match (moved, ft) {
                            (false, Ty::Ptr(_, t)) => caps.push((n.clone(), **t, true, *off)),
                            _ => caps.push((n.clone(), *ft, false, *off)),
                        }
                    }
                }
                (cd.parent, cd.k + 1)
            }
            None => (body_id, 0),
        };
        if root == self.root && base_k > 0 {
            return Ok(None);
        }
        // (the callee's body is typed and compiled with the traits in scope where it is written: Program::blanket_method)
        let _scope = self.prog.scope_guard(body_id);
        let extra: Vec<(String, Ty)> = caps.iter().map(|c| (c.0.clone(), c.1)).collect();
        let distinguish_bound_receivers = super::needs_bound_receiver(self.prog, root);
        let mut gen_params = gen_params_of(self.prog, f, root, body_id, distinguish_bound_receivers);
        if let (Some(closure), Some(bounds)) = (self.prog.closures.get(&body_id), closure_param_bounds) {
            add_inferred_closure_params(self.prog, &mut gen_params, f, sig, &env, closure.n_parent, fnptr, &bounds, &extra);
        }
        if root != body_id && let Some(calls) = &closure_bound_calls {
            self.prog.give_closure_calls(root, calls);
        }
        // A specialized body is rebuilt for this expansion. Its expression addresses are valid only for this call.
        let shared_body = flat_adapter.is_none() && projected_body.is_none();
        let cached = if shared_body { self.inl.inferred.lock().unwrap().get(&target).cloned() } else { None };
        let (lets, margs, texts) = match cached {
            Some(x) => x,
            None => {
                let origin = self.inl.user_origins.get(&body_id).map(|origin| (origin.scope_line_base, origin.first_col));
                let ((lets, _, _), margs, texts, ambiguous) =
                    crate::ast_infer::infer_ctx_margs(self.prog, f.sig.recv.is_some(), &f.sig.params, &f.block, sig, &env, &extra, Some(sig.ret), Some((root, base_k)), &gen_params, origin, f.sig.ret.as_ref(), path_callback, &path_captures);
                if ambiguous.is_some() {
                    // Compile the callee at its own source location.
                    return Ok(None);
                }
                let inferred = (lets, std::sync::Arc::new(margs), texts);
                if !shared_body {
                    inferred
                } else {
                    // (the entry already there, if another thread inferred the callee meanwhile: the one the cache keeps)
                    self.inl.inferred.lock().unwrap().entry(target).or_insert(inferred).clone()
                }
            }
        };
        self.inlined += 1;
        // The continuation (the return value is the block's parameter)
        let cont = self.b.create_block();
        let sret = is_sret(sig);
        let ret_ty = if sret { None } else { clif_ty(sig.ret) };
        let rv = ret_ty.map(|t| self.b.append_block_param(cont, t));
        let entry = self.b.create_block();
        self.b.ins().jump(entry, &[]);
        self.b.switch_to_block(entry);
        // Switch to the callee's state
        let s_scopes = std::mem::replace(&mut self.scopes, vec![vec![]]);
        // Method items bound by let are local aliases. A callee's parameter
        // must not remove a caller's alias, even if it has the same name.
        let s_aliases = std::mem::take(&mut self.fn_aliases);
        let s_loops = std::mem::take(&mut self.loops);
        let s_label = self.pending_label.take();
        let s_ret = std::mem::replace(&mut self.ret, sig.ret);
        let s_main = std::mem::replace(&mut self.is_main, false);
        // (a closure body's `let _ = s;` of what it does not capture reads nothing, as where it is compiled on its own)
        let s_fake = std::mem::replace(&mut self.fake_reads, self.prog.closures.get(&body_id).map(|cd| cd.fake_reads.clone()).unwrap_or_default());
        let user_origin = self.inl.user_origins.get(&body_id).copied();
        let s_user = std::mem::replace(&mut self.user_code, user_origin.is_some());
        let s_ovf = std::mem::replace(&mut self.overflow_checks, self.prog.overflow_checks && user_origin.is_some());
        let caller_origin = self.origin;
        self.origin = user_origin.unwrap_or(caller_origin);
        let s_ipb = self.index_panic_block.take();
        let s_caller = std::mem::replace(&mut self.caller_loc, false);
        let s_const_fn = std::mem::replace(&mut self.const_fn, self.prog.sigs[body_id as usize].is_const);
        let s_const_initializer = std::mem::take(&mut self.const_initializer);
        let s_self = std::mem::replace(&mut self.self_sid, env.self_sid);
        let s_sret = std::mem::replace(&mut self.sret, if sret { args.first().copied() } else { None });
        let s_lets = std::mem::replace(&mut self.lets, lets);
        let s_taken = std::mem::replace(&mut self.addr_taken, addr_taken(&f.block, &self.prog.prim_mut_methods));
        let s_env = std::mem::replace(&mut self.env, env);
        let s_caps = std::mem::replace(&mut self.caps, caps);
        let s_root = std::mem::replace(&mut self.root, root);
        // Generic associated calls in the expanded body use the callee's concrete substitutions.
        let s_concrete = std::mem::replace(&mut self.concrete_generic_inst, self.prog.sigs[root as usize].is_generic());
        let s_cast_lints = std::mem::replace(&mut self.cast_lints, self.prog.cast_lints_of_fn(root));
        let s_closure_body = std::mem::replace(&mut self.closure_body, root != body_id);
        let s_edition = std::mem::replace(&mut self.edition, self.prog.edition_of_fn(root));
        // (the callee's own: its parameters declared as its type parameters, and a closure's captures that are root's)
        let mut gargs = generic_args_of(self.prog, &f.sig.params, root, root == body_id);
        if root != body_id {
            gargs.extend(super::capture_generic_args(self.prog, root, body_id, sig));
        }
        let s_gargs = std::mem::replace(&mut self.generic_args, gargs);
        let s_gparams = std::mem::replace(&mut self.gen_params, gen_params);
        let s_distinguish = std::mem::replace(&mut self.distinguish_bound_receivers, distinguish_bound_receivers);
        let s_bound_call = std::mem::take(&mut self.bound_call);
        let s_const_owner = self.const_owner.take();
        let s_glets = std::mem::take(&mut self.gen_lets);
        let s_gpend = self.gen_pending.take();
        let s_notparam = (std::mem::take(&mut self.not_param_lets), self.not_param_pending.take());
        let s_giter = (std::mem::take(&mut self.gen_iter_lets), self.gen_iter_pending.take());
        let s_cix = std::mem::take(&mut self.closure_ix);
        let s_hint = self.closure_hint.take();
        let s_seg = self.seg_self.take();
        let s_segt = self.seg_targs.take();
        let s_lb = std::mem::take(&mut self.loop_bounds);
        let s_pb = self.pending_bound.take();
        let s_pp = self.pending_pair.take();
        let s_checked = std::mem::replace(&mut self.checked, (None, vec![]));
        let s_hoisted = std::mem::take(&mut self.hoisted);
        let s_fmt = std::mem::replace(&mut self.in_fmt_args, 0);
        let s_owned = std::mem::take(&mut self.owned);
        let s_temps = std::mem::take(&mut self.temps);
        let s_ob = std::mem::replace(&mut self.owned_binds, 0);
        let s_scrut = self.last_scrut.take();
        let s_margs = std::mem::replace(&mut self.margs, margs);
        let s_texts = std::mem::replace(&mut self.texts, texts);
        let s_iret = std::mem::replace(&mut self.inline_ret, Some(cont));
        // The caller's source expression takes its instantiated call regions after the expansion.
        let call_regions = self.rg.st.as_deref_mut().and_then(|state| state.last_call.take());
        let took_regions = self.rg.last_took.take();
        self.inline_depth += 1;
        let r = self.inline_body(f, sig, if sret { &args[1..] } else { args });
        self.inline_depth -= 1;
        // Restore
        self.scopes = s_scopes;
        self.fn_aliases = s_aliases;
        self.loops = s_loops;
        self.pending_label = s_label;
        self.ret = s_ret;
        self.is_main = s_main;
        self.fake_reads = s_fake;
        self.user_code = s_user;
        self.origin = caller_origin;
        self.overflow_checks = s_ovf;
        self.index_panic_block = s_ipb;
        self.caller_loc = s_caller;
        self.const_fn = s_const_fn;
        self.const_initializer = s_const_initializer;
        self.self_sid = s_self;
        self.sret = s_sret;
        self.lets = s_lets;
        self.addr_taken = s_taken;
        self.env = s_env;
        self.caps = s_caps;
        self.root = s_root;
        self.concrete_generic_inst = s_concrete;
        self.cast_lints = s_cast_lints;
        self.closure_body = s_closure_body;
        self.edition = s_edition;
        self.generic_args = s_gargs;
        self.gen_params = s_gparams;
        self.distinguish_bound_receivers = s_distinguish;
        self.bound_call = s_bound_call;
        self.const_owner = s_const_owner;
        self.gen_lets = s_glets;
        self.gen_pending = s_gpend;
        (self.not_param_lets, self.not_param_pending) = s_notparam;
        (self.gen_iter_lets, self.gen_iter_pending) = s_giter;
        self.closure_ix = s_cix;
        self.closure_hint = s_hint;
        self.seg_self = s_seg;
        self.seg_targs = s_segt;
        self.loop_bounds = s_lb;
        self.pending_bound = s_pb;
        self.pending_pair = s_pp;
        self.checked = s_checked;
        self.hoisted = s_hoisted;
        self.in_fmt_args = s_fmt;
        self.owned = s_owned;
        self.temps = s_temps;
        self.owned_binds = s_ob;
        self.last_scrut = s_scrut;
        self.margs = s_margs;
        self.texts = s_texts;
        self.inline_ret = s_iret;
        if let Some(state) = self.rg.st.as_deref_mut() {
            state.last_call = call_regions;
        }
        self.rg.last_took = took_regions;
        r?;
        self.b.switch_to_block(cont);
        Ok(Some(rv))
    }

    /// The callee's body (the same as body, but the parameters are the given values)
    fn inline_body(&mut self, f: &ItemFn, sig: &FnSig, args: &[Value]) -> R<()> {
        let mut params = args.iter().copied();
        let mut names: Vec<String> = vec![];
        if f.sig.recv.is_some() {
            names.push("self".to_string());
        }
        for (p, _) in &f.sig.params {
            names.push(pat_name(p)?);
        }
        for (name, &ty) in names.into_iter().zip(&sig.params) {
            if !ty.is_agg() && clif_ty(ty).is_none() {
                self.bind(name, ty, None);
                continue;
            }
            let Some(mut v) = params.next() else {
                return Err("internal: parameter count mismatch (inline)".into());
            };
            if ty.is_fat() {
                // (the caller passes a fat pointer's pair as it is (push_arg): the body takes a copy of its own)
                let tmp = self.temp(ty);
                self.copy(tmp, v, ty);
                v = tmp;
            }
            if ty.is_agg() {
                // (already copied by the caller: use that memory and drop it at the end of the body)
                self.scopes.last_mut().unwrap().push((name, Loc::Ptr(v), ty));
                self.own_local(Loc::Ptr(v), ty, true);
            } else {
                self.bind(name, ty, Some(v));
            }
        }
        // (a closure: expose the captures as fields of `__env`)
        if !self.caps.is_empty() {
            let env = match self.lookup("__env") {
                Some((l, _)) => self.loc_value(l),
                None => None,
            };
            let env = env.ok_or("closure without environment (inline)")?;
            for (n, t, by_ref, off) in self.caps.clone() {
                let a = if by_ref { self.load_pointer_word(env, off as i32) } else { self.addr_plus(env, off as i32) };
                let loc = if clif_ty(t).is_none() && !t.is_agg() { Loc::Zst(self.bk.fresh_zst()) } else { Loc::Ptr(a) };
                self.scopes.last_mut().unwrap().push((n, loc, t));
            }
        }
        let (v, t) = self.block(&f.block, Some(self.ret))?;
        if t == Ty::Never {
            self.b.ins().trap(TrapCode::unwrap_user(1));
            return Ok(());
        }
        // (the coercions of the body's value to the result type, as `body` makes them: `*mut T` for a `*const T`)
        let (v, t) = if t != self.ret { self.deref_coerce(v, t, self.ret) } else { (v, t) };
        self.same(SP, t, self.ret)?;
        self.drop_for_exit(0, 0);
        self.emit_return(v);
        Ok(())
    }
}
