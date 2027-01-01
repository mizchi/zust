use super::*;
use crate::parse::GArg;


/// The char methods that take the char by value and give a bool: the ones a str pattern can name (`char::is_numeric`)
const CHAR_PREDS: [&str; 7] = ["is_alphabetic", "is_alphanumeric", "is_numeric", "is_whitespace", "is_lowercase", "is_uppercase", "is_control"];

impl Cx<'_> {
    pub(crate) fn slice_non_null_data(&mut self, data: Value, element: Ty) -> Value {
        // Empty slices can have no allocation. Their data pointer is still non-null and aligned.
        // (no other pointer to an element is less than its alignment)
        let alignment = self.prog.size_align(element).1;
        let dangling = self.b.ins().iconst(PTR, i64::from(alignment));
        self.b.ins().umax(data, dangling)
    }

    /// The data pointer of `base`, a sequence to take a slice of, as the slice's: a Vec with no allocation has a null
    /// one, which an `Option<&[T]>` has for its None. A slice's and an array's are never null
    pub(crate) fn vec_data(&mut self, base: &Expr, data: Value, element: Ty) -> Value {
        match self.peek(base).map(|t| self.strip_refs(t)) {
            Some(Ty::Slice(_) | Ty::Array(..)) => data,
            _ => self.slice_non_null_data(data, element),
        }
    }

    pub(crate) fn slice_to_array_ref(source: Ty, target: Ty) -> bool {
        matches!((source, target), (Ty::Ref(sm, Ty::Slice(se)), Ty::Ref(tm, Ty::Array(te, _))) if sm == tm && se == te)
    }

    /// Built-in methods of arrays / slices (len / is_empty / get / get_mut / first / last / swap / contains)
    /// The instance of `Result<t, E>` (E is the name of a type in the prelude)
    pub(crate) fn result_of(&self, t: Ty, e: &str) -> Option<Ty> {
        let r = *self.prog.struct_index.get("Result")?;
        let ei = *self.prog.struct_index.get(e)?;
        self.prog.instantiate(r, vec![t, Ty::Struct(ei)]).ok().map(Ty::Struct)
    }

    /// Whether `recv.splitn(n, p)` is a slice's (`__exr_slice_splitn`), not a str's: the receiver is known to be a slice
    /// or an array, or p is a closure and the receiver (or the base of its range, `s[..]`) is not known to be text
    fn slice_splitn(&self, recv: &Expr, args: &[Expr]) -> bool {
        let text = |t: Option<Ty>| match t.map(|t| self.strip_refs(t)) {
            Some(Ty::Str) => true,
            Some(Ty::Struct(sid)) => self.prog.structs[self.prog.base_of(sid) as usize].name == "String",
            _ => false,
        };
        let t = self.peek(recv);
        if matches!(t.map(|t| self.strip_refs(t)), Some(Ty::Slice(_) | Ty::Array(..))) {
            return true;
        }
        let base_text = matches!(strip_paren(recv), Expr::Index(b, ix, _) if matches!(&**ix, Expr::Range(..)) && text(self.peek(b)));
        matches!(args.get(1).map(strip_paren), Some(Expr::Closure(..))) && !text(t) && !base_text
    }

    /// The receiver is known to be a slice, an array or a Vec (through references): no str
    pub(crate) fn slice_recv(&self, recv: &Expr) -> bool {
        match self.peek(recv).map(|t| self.strip_refs(t)) {
            Some(Ty::Slice(_) | Ty::Array(..)) => true,
            Some(Ty::Struct(sid)) => self.vec_fields(sid).is_some(),
            _ => false,
        }
    }

    /// `b.try_into()` of a `Box<[T]>` into a `Box<[T; N]>` (miniz_oxide's `vec![0; N].into_boxed_slice().try_into()`),
    /// rs the Result: the same allocation, Ok when the length is N, else Err with the original owner back
    pub(crate) fn owned_slice_try_into(&mut self, recv: &Expr, rs: u32, n: u32) -> R<V> {
        let (v, vt) = self.expr(recv, None)?;
        let Some(v) = v else { return Ok((None, Ty::Never)) };
        let vs = &self.prog.structs[rs as usize].variants;
        let okv = vs.iter().position(|v| v.name == "Ok").ok_or("internal: no Ok")?;
        let errv = vs.iter().position(|v| v.name == "Err").ok_or("internal: no Err")?;
        let (ok_off, err_off) = (vs[okv].fields[0].2, vs[errv].fields[0].2);
        let p = self.load_pointer_word(v, 0);
        let len = self.load_fat_metadata(v, 0);
        let out = self.temp(Ty::Struct(rs));
        let c = self.b.ins().icmp_imm_u(IntCC::Equal, len, n as i64);
        let (yes, no, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.ins().brif(c, yes, &[], no, &[]);
        self.b.switch_to_block(yes);
        self.store_tag(out, rs, okv);
        self.b.ins().store(mf(), p, out, ok_off as i32);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(no);
        self.store_tag(out, rs, errv);
        let dst = self.addr_plus(out, err_off as i32);
        self.copy(dst, v, vt);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        Ok((Some(out), Ty::Struct(rs)))
    }

    /// `v.try_into()` of a `Vec<T>` into a `[T; N]` (aho-corasick's `<[Vec<PatternID>; N]>::try_from(vec![..])`), rs
    /// the Result: the elements moved into the array when the length is N (the buffer freed, as the Vec is left
    /// empty), else Err with the Vec back. boxed: into a `Box<[T; N]>`, the elements moved to a new allocation
    pub(crate) fn vec_try_into_array(&mut self, recv: &Expr, rs: u32, n: u32, boxed: bool) -> R<V> {
        let (v, vt) = self.expr(recv, None)?;
        let Some(v) = v else { return Ok((None, Ty::Never)) };
        let Ty::Struct(vsid) = vt else { return err(SP, "internal: a Vec's try_into") };
        let Some((po, lo, et)) = self.vec_fields(vsid) else { return err(SP, "internal: a Vec's try_into") };
        let vs = &self.prog.structs[rs as usize].variants;
        let okv = vs.iter().position(|v| v.name == "Ok").ok_or("internal: no Ok")?;
        let errv = vs.iter().position(|v| v.name == "Err").ok_or("internal: no Err")?;
        let (ok_off, err_off) = (vs[okv].fields[0].2, vs[errv].fields[0].2);
        let p = self.load_pointer_word(v, po as i32);
        let len = self.load_pointer_word(v, lo as i32);
        let out = self.temp(Ty::Struct(rs));
        let c = self.b.ins().icmp_imm_u(IntCC::Equal, len, n as i64);
        let (yes, no, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.ins().brif(c, yes, &[], no, &[]);
        self.b.switch_to_block(yes);
        self.store_tag(out, rs, okv);
        let dst = self.addr_plus(out, ok_off as i32);
        let array = Ty::Array(intern(et), n);
        if boxed {
            let (size, align) = self.prog.size_align(array);
            let sz = self.b.ins().iconst(types::I64, size.max(1) as i64);
            let bx = self.alloc_box(sz, align).or_else(|e| err(SP, e))?;
            self.copy(bx, p, array);
            self.store_scalar(Ty::Usize, bx, dst, 0);
        } else {
            self.copy(dst, p, array);
        }
        let z = self.b.ins().iconst(types::I64, 0);
        self.store_scalar(Ty::Usize, z, v, lo as i32);
        self.drop_in_place(v, vt);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(no);
        self.store_tag(out, rs, errv);
        let dst = self.addr_plus(out, err_off as i32);
        self.copy(dst, v, vt);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        Ok((Some(out), Ty::Struct(rs)))
    }

    pub(crate) fn builtin_method(&mut self, mc: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let Expr::MethodCall(mc_recv, mc_name, mc_tf, mc_args, _) = mc else { unreachable!() };
        let mc_recv: &Expr = mc_recv;
        let _ = (mc_name, mc_tf, mc_args);
        let name = mc_name.to_string();
        // `(&[]).as_ptr()` gets its otherwise unconstrained element
        // from the expected pointer, just as an empty array argument does.
        if name == "as_ptr" && mc_args.is_empty() && mc_tf.is_empty()
            && let Some(Ty::Ptr(false, element)) = expected
            && let Expr::Ref(false, array) = strip_paren(mc_recv)
            && let literal @ Expr::Array(xs) = strip_paren(array) && xs.is_empty()
            && !element.is_unsized() && !has_hole(self.prog, *element)
        {
            self.lets.insert(literal as *const Expr as usize, Ty::Array(element, 0));
        }
        // (an array's `map(f)`: the prelude's `__exr_array_map(a, f)`, which moves the array in. Through references
        // too, `keys.map(..)` of a `keys: &[__m128i; RK]` (aes's VAES backends): the array copied out by `*keys`, as
        // rustc's autoderef takes it by value)
        // (the receiver's type peeked only for a `map`: builtin_method is asked of each method call)
        let array_map = name == "map" && mc_args.len() == 1 && self.prog.index.contains_key("__exr_array_map");
        let (mut refs, mut recv_ty) = (0, if array_map { self.peek(mc_recv) } else { None });
        while let Some(Ty::Ref(_, inner)) = recv_ty {
            refs += 1;
            recv_ty = Some(*inner);
        }
        if array_map
            && (matches!(recv_ty, Some(Ty::Array(..)))
                || matches!(strip_paren(mc_recv), Expr::MethodCall(array, m, g, a, _)
                    if m == "clone" && g.is_empty() && a.is_empty() && matches!(self.peek(array), Some(Ty::Array(..)))))
        {
            let mut array = mc_recv.clone();
            for _ in 0..refs {
                array = Expr::Unary("*".into(), Box::new(Expr::Paren(Box::new(array))), crate::parse::Span::default());
            }
            let call: &Expr = self.keep_expr(Expr::Call(Box::new(path_expr("__exr_array_map")), vec![array, mc_args[0].clone()]));
            // (the closure's types that inference gave the written one, by its address and its parameters' (the
            // return type from the expected array: `let r: [u32; 2] = a.map(|_| mk())`), now the copy's)
            if let (Expr::Call(_, ca), Expr::Closure(_, ps, ..)) = (call, &mc_args[0]) {
                if let Expr::Closure(_, cps, ..) = &ca[1] {
                    let pairs: Vec<(usize, usize)> = std::iter::once((&mc_args[0] as *const Expr as usize, &ca[1] as *const Expr as usize))
                        .chain(ps.iter().zip(cps).map(|(p, q)| (&p.0 as *const Pat as usize, &q.0 as *const Pat as usize)))
                        .collect();
                    for (from, to) in pairs {
                        if let Some(t) = self.lets.get(&from).copied() {
                            self.lets.insert(to, t);
                        }
                    }
                }
            }
            // (an expected array decides the closure's result, `let w: [u64; 2] = rk.map(Word::broadcast)` (aes's soft
            // backend, #2142): its U, and from it the Self of a trait's fn passed as the closure)
            let want = expected.filter(|&t| matches!(t, Ty::Array(..)) && !self.prog.has_param(t) && !has_hole(self.prog, t));
            return Ok(Some(self.expr(call, want)?));
        }
        // sort / binary_search of arrays / slices: prelude fns (`__exr_slice_sort(&mut a)`)
        let slice_fn = match name.as_str() {
            "sort" | "sort_unstable" => Some(("__exr_slice_sort", true)),
            "sort_by" | "sort_unstable_by" => Some(("__exr_slice_sort_by", true)),
            "sort_by_key" | "sort_unstable_by_key" => Some(("__exr_slice_sort_by_key", true)),
            "sort_by_cached_key" => Some(("__exr_slice_sort_by_cached_key", true)),
            "binary_search" => Some(("__exr_slice_bsearch", false)),
            "binary_search_by" => Some(("__exr_slice_bsearch_by", false)),
            "partition_point" => Some(("__exr_slice_partition_point", false)),
            "binary_search_by_key" => Some(("__exr_slice_bsearch_by_key", false)),
            "windows" => Some(("__exr_slice_windows", false)),
            "is_sorted" => Some(("__exr_slice_is_sorted", false)),
            "is_sorted_by" => Some(("__exr_slice_is_sorted_by", false)),
            "is_sorted_by_key" => Some(("__exr_slice_is_sorted_by_key", false)),
            "chunks" => Some(("__exr_slice_chunks", false)),
            "chunks_exact" => Some(("__exr_slice_chunks_exact", false)),
            "chunks_mut" => Some(("__exr_slice_chunks_mut", true)),
            "chunks_exact_mut" => Some(("__exr_slice_chunks_exact_mut", true)),
            "rchunks" => Some(("__exr_slice_rchunks", false)),
            "rchunks_exact" => Some(("__exr_slice_rchunks_exact", false)),
            "rchunks_mut" => Some(("__exr_slice_rchunks_mut", true)),
            "rchunks_exact_mut" => Some(("__exr_slice_rchunks_exact_mut", true)),
            "as_ptr_range" => Some(("__exr_slice_as_ptr_range", false)),
            "as_mut_ptr_range" => Some(("__exr_slice_as_mut_ptr_range", true)),
            "split_first_chunk" => Some(("__exr_slice_split_first_chunk", false)),
            "first_chunk" => Some(("__exr_slice_first_chunk", false)),
            "last_chunk" => Some(("__exr_slice_last_chunk", false)),
            "first_chunk_mut" => Some(("__exr_slice_first_chunk_mut", true)),
            "last_chunk_mut" => Some(("__exr_slice_last_chunk_mut", true)),
            "split_last_chunk" => Some(("__exr_slice_split_last_chunk", false)),
            "align_to" => Some(("__exr_slice_align_to", false)),
            "align_to_mut" => Some(("__exr_slice_align_to_mut", true)),
            "as_chunks" => Some(("__exr_slice_as_chunks", false)),
            "as_chunks_mut" => Some(("__exr_slice_as_chunks_mut", true)),
            "as_rchunks" => Some(("__exr_slice_as_rchunks", false)),
            "as_rchunks_mut" => Some(("__exr_slice_as_rchunks_mut", true)),
            "to_vec" => Some(("__exr_slice_to_vec", false)),
            // (`[T]::repeat`; a str's is its own)
            "repeat" if mc_args.len() == 1 && self.slice_recv(mc_recv) => Some(("__exr_slice_repeat", false)),
            "copy_from_slice" => Some(("__exr_slice_copy_from", true)),
            "clone_from_slice" => Some(("__exr_slice_clone_from", true)),
            "split_at" => Some(("__exr_slice_split_at", false)),
            "split_at_mut" => Some(("__exr_slice_split_at_mut", true)),
            "split_at_checked" => Some(("__exr_slice_split_at_checked", false)),
            "split_at_mut_checked" => Some(("__exr_slice_split_at_mut_checked", true)),
            "split_at_unchecked" => Some(("__exr_slice_split_at_unchecked", false)),
            "split_at_mut_unchecked" => Some(("__exr_slice_split_at_mut_unchecked", true)),
            "split_first" => Some(("__exr_slice_split_first", false)),
            "split_first_mut" => Some(("__exr_slice_split_first_mut", true)),
            "split_last" => Some(("__exr_slice_split_last", false)),
            "split_last_mut" => Some(("__exr_slice_split_last_mut", true)),
            "split" if self.slice_recv(mc_recv) => Some(("__exr_slice_split", false)),
            "rsplit" if self.slice_recv(mc_recv) => Some(("__exr_slice_rsplit", false)),
            "split_inclusive" if self.slice_recv(mc_recv) => Some(("__exr_slice_split_inclusive", false)),
            "split_mut" if self.slice_recv(mc_recv) => Some(("__exr_slice_split_mut", true)),
            // (a slice's splitn takes a predicate; a str's (`"a,b"[..].splitn(2, ',')`) is the str helper's, also where
            // the type of the range's receiver is not known here)
            "splitn" if self.slice_splitn(mc_recv, mc_args) => Some(("__exr_slice_splitn", false)),
            "rsplitn" if self.slice_splitn(mc_recv, mc_args) => Some(("__exr_slice_rsplitn", false)),
            // (a slice's to_owned is its to_vec: only a receiver known to be one. An array's is a clone of it, a
            // `[T; N]`, and a str's a String, also of a `s[..n]` whose type is not known here)
            "to_owned" if matches!(self.peek(mc_recv).map(|t| self.strip_refs(t)), Some(Ty::Slice(_))) => Some(("__exr_slice_to_vec", false)),
            "reverse" => Some(("__exr_slice_reverse", true)),
            "fill" => Some(("__exr_slice_fill", true)),
            "fill_with" => Some(("__exr_slice_fill_with", true)),
            "rotate_left" => Some(("__exr_slice_rotate_left", true)),
            "copy_within" => Some(("__exr_slice_copy_within", true)),
            "rotate_right" => Some(("__exr_slice_rotate_right", true)),
            // (a slice's: not a str's, which has its own (a receiver known to be no text))
            "starts_with" if self.slice_recv(mc_recv) => Some(("__exr_slice_starts_with", false)),
            "ends_with" if self.slice_recv(mc_recv) => Some(("__exr_slice_ends_with", false)),
            "strip_prefix" if self.slice_recv(mc_recv) => Some(("__exr_slice_strip_prefix", false)),
            "strip_suffix" if self.slice_recv(mc_recv) => Some(("__exr_slice_strip_suffix", false)),
            // (`[u8]::eq_ignore_ascii_case`, chrono's scan.rs)
            "eq_ignore_ascii_case" if self.slice_recv(mc_recv) => Some(("__exr_slice_eq_ignore_ascii_case", false)),
            // (`[u8]::is_ascii`, data-encoding's `output.is_ascii()`)
            "trim_ascii" if self.slice_recv(mc_recv) => Some(("__exr_slice_trim_ascii", false)),
            "trim_ascii_start" if self.slice_recv(mc_recv) => Some(("__exr_slice_trim_ascii_start", false)),
            "trim_ascii_end" if self.slice_recv(mc_recv) => Some(("__exr_slice_trim_ascii_end", false)),
            "is_ascii" if self.slice_recv(mc_recv) => Some(("__exr_slice_is_ascii", false)),
            // (`[u8]::utf8_chunks`, jiff's strtime printer)
            "utf8_chunks" if self.slice_recv(mc_recv) => Some(("__exr_slice_utf8_chunks", false)),
            _ => None,
        }
        .filter(|(f, _)| self.prog.index.contains_key(*f));
        // `names.join(", ")` / `parts.concat()` (a Vec / array / slice whose elements are &str / String)
        if matches!(name.as_str(), "join" | "concat")
            && mc_args.len() <= 1
            && self.prog.index.contains_key("__exr_join_str")
        {
            let own = match self.peek(&*mc_recv).map(|t| self.strip_refs(t)) {
                // (the join of a struct that is not a Vec (`path_buf.join("x")`) is not built in)
                Some(Ty::Struct(sid)) => self.vec_fields(sid).is_none(),
                _ => false,
            };
            // (a join of elements that are text by `Borrow<str>` (clap's `Vec<Id>`) or a `Cow<str>`: std's
            // `[S]::join` for `S: Borrow<str>`, as the join of the elements' `&str`s)
            // (a place only: the receiver is written again in the block, and a closure in it would be another)
            if !own && name == "join" && mc_args.len() == 1 && is_place_expr(mc_recv) && let Some(ne) = self.join_borrowed_strs(mc_recv, &mc_args[0]) {
                let ne = self.keep_expr(ne);
                return self.expr(ne, None).map(Some);
            }
            if !own {
                // (a temporary receiver `vec![..].join(..)` is evaluated with a `&` added and dropped at the end of the statement)
                let r = &*mc_recv;
                let re: Expr = if is_place_expr(r) { r.clone() } else { Expr::Ref(false, Box::new(Expr::Paren(Box::new(r.clone())))) };
                let (base, len, elem) = self.indexable(&re)?;
                if name == "concat" && mc_args.is_empty() && let Ty::Ref(false, Ty::Slice(inner)) = elem {
                    let fat = self.make_fat_v(base, len);
                    let st = Ty::Ref(false, intern(Ty::Slice(intern(elem))));
                    return self.call_named("__exr_concat_slices", vec![**inner], &[(fat, st)], SP).map(Some);
                }
                // concat of a Vec of Vecs: clone the elements into one Vec
                if let (Ty::Struct(es), "concat") = (elem, name.as_str()) {
                    if let Some((_, _, inner)) = self.vec_fields(es) {
                        let fat = self.make_fat_v(base, len);
                        let st = Ty::Ref(false, intern(Ty::Slice(intern(elem))));
                        let (v, t) = self.call_named("__exr_concat_vec", vec![inner], &[(fat, st)], SP)?;
                        return Ok(Some((v, t)));
                    }
                }
                // (a join of `Cow<[T]>`s, and std's `[V]::join` for `V: Borrow<[T]>` of a Vec's or a slice's elements:
                // `[vec![1], vec![2, 3]].join(&0)`, of a separator `&T` or `&[T]`)
                let slice_join = match elem {
                    Ty::Struct(es) if self.prog.struct_index.get("Cow") == Some(&self.prog.base_of(es)) => {
                        self.prog.structs[es as usize].args.first().map(|&inner| ("__exr_join_cow", inner))
                    }
                    Ty::Struct(es) if self.prog.structs[self.prog.base_of(es) as usize].name == "Vec" => {
                        self.vec_fields(es).map(|(_, _, inner)| ("__exr_join_vec", inner))
                    }
                    Ty::Ref(false, Ty::Slice(inner)) => Some(("__exr_join_slices", **inner)),
                    _ => None,
                };
                if let ("join", [separator], Some((join_fn, inner))) = (name.as_str(), &mc_args[..], slice_join)
                    && self.prog.index.contains_key(join_fn)
                {
                    let contents = self.make_fat_v(base, len);
                    let contents_ty = Ty::Ref(false, intern(Ty::Slice(intern(elem))));
                    let one_ty = Ty::Ref(false, intern(inner));
                    let slice_ty = Ty::Ref(false, intern(Ty::Slice(intern(inner))));
                    let expected = match self.peek(separator) {
                        Some(Ty::Ref(true, _)) => None,
                        Some(Ty::Ref(false, Ty::Slice(i))) if **i == inner => Some(slice_ty),
                        _ if matches!(strip_paren(separator), Expr::Ref(true, _)) => None,
                        _ => Some(one_ty),
                    };
                    let (value, ty) = self.expr(separator, expected)?;
                    let Some(value) = value else { return Ok(Some((None, Ty::Never))) };
                    let value = match ty {
                        Ty::Ref(false, i) if *i == inner => self.make_fat(value, 1),
                        Ty::Ref(false, Ty::Slice(i)) if **i == inner => value,
                        _ => return err(SP, format!("invalid separator type for slice join: `{}`", self.prog.tn(ty))),
                    };
                    return self.call_named(join_fn, vec![inner], &[(contents, contents_ty), (value, slice_ty)], SP).map(Some);
                }
                let f = match elem {
                    Ty::Ref(_, Ty::Str) => "__exr_join_str",
                    Ty::Struct(es) if self.prog.structs[es as usize].name == "String" => "__exr_join_string",
                    // (and a concat, the join with no separator: std's `[S]::concat` for `S: Borrow<str>`)
                    Ty::Struct(es) if self.prog.structs[es as usize].name == "__CowStr" && self.prog.index.contains_key("__exr_join_cowstr") => "__exr_join_cowstr",
                    t => return err(SP, format!("`{name}` on elements of type `{}` is not supported", self.prog.tn(t))),
                };
                let fat = self.make_fat_v(base, len);
                let st = Ty::Ref(false, intern(Ty::Slice(intern(elem))));
                let sref = Ty::Ref(false, intern(Ty::Str));
                let sep = match mc_args.first() {
                    Some(a) if self.peek(a) == Some(Ty::Char) => {
                        let (v, _) = self.expr(a, Some(Ty::Char))?;
                        self.char_to_str(v.unwrap(), SP)?
                    }
                    Some(a) => {
                        let (v, t) = self.expr(a, Some(sref))?;
                        self.same(SP, t, sref)?;
                        v.unwrap()
                    }
                    None => {
                        let e: Expr = Expr::Lit("\"\"".to_string(), crate::parse::Pos::default());
                        self.lowered(e, Some(sref))?.0.unwrap()
                    }
                };
                return self.call_named(f, vec![Ty::Unit], &[(fat, st), (sep, sref)], SP).map(Some);
            }
        }
        // `v.drain(a..b)` / `v.drain(..)`: Vec::__drain(lo, hi)
        if name == "drain" && mc_args.len() == 1 {
            if let (Expr::Range(rg_start, rg_end, rg_closed), Some(Ty::Struct(sid))) = (strip_paren(&mc_args[0]), self.peek(&*mc_recv).map(|t| self.strip_refs(t))) {
                // (a String's too: `s.drain(..5)`, its chars)
                let is_string = self.prog.structs[self.prog.base_of(sid) as usize].name == "String";
                if (self.vec_fields(sid).is_some() || is_string) && self.prog.method(sid, "__drain").is_some() {
                    let r = &*mc_recv;
                    let lo: Expr = match rg_start {
                        Some(e) => (**e).clone(),
                        None => Expr::Lit("0usize".to_string(), crate::parse::Pos::default()),
                    };
                    // Evaluate the receiver once, including a place such as `v[next(&mut i)]`.
                    let local = matches!(strip_paren(r), Expr::Path(None, p) if p.segs.len() == 1);
                    let temporary_place = self.temp_root(r).is_some();
                    if !is_place_expr(r) || temporary_place {
                        // Preserve the receiver's temporaries through the enclosing statement.
                        let (method, args) = match (rg_end, *rg_closed) {
                            (Some(end), true) => ("__drain_incl", vec![lo, (**end).clone()]),
                            (Some(end), false) => ("__drain", vec![lo, (**end).clone()]),
                            (None, _) => ("__drain_to_end", vec![lo]),
                        };
                        let receiver = Box::new(r.clone());
                        let direct = self.bk.direct.len();
                        if direct != 0 {
                            borrowck::copy_marks(r, &receiver, &mut self.bk.direct, 0);
                        }
                        let receiver = if temporary_place { Box::new(Expr::Ref(true, receiver)) } else { receiver };
                        let call = self.keep_expr(Expr::MethodCall(receiver, method.into(), vec![], args, Default::default()));
                        let result = self.expr(call, None).map(Some);
                        self.bk.direct.truncate(direct);
                        return result;
                    }
                    let recv: Expr = if local { Expr::Paren(Box::new(r.clone())) } else { path_expr("__exr_drain_recv") };
                    // (`..=e`: the inclusive end as it is, `__drain_incl` checks it against usize::MAX before the + 1)
                    let (m, hi): (&str, Expr) = match (rg_end, *rg_closed) {
                        (Some(e), true) => ("__drain_incl", (**e).clone()),
                        (Some(e), _) => ("__drain", (**e).clone()),
                        (None, _) => ("__drain", mcall(recv.clone(), "len", vec![])),
                    };
                    // (a place's bounds are evaluated before it is borrowed, as rustc's two-phase borrow of the
                    // receiver: `self.bytes.drain(..self.len() - len)` (regex-syntax's literal.rs). Only a place whose
                    // evaluation runs nothing the bounds could change or see, a variable's own fields through
                    // references: `rows[next(&mut i)]` and a field through a type's own `Deref` (`w.data` of a `W:
                    // DerefMut`) are evaluated first, as rustc does)
                    fn fields_of_var(cx: &Cx<'_>, e: &Expr) -> bool {
                        match e {
                            Expr::Path(None, _) => true,
                            Expr::Paren(b) => fields_of_var(cx, b),
                            Expr::Field(b, f, _) => {
                                let own = match cx.peek(b).map(|t| cx.strip_refs(t)) {
                                    Some(Ty::Struct(sid)) => cx.prog.structs[sid as usize].fields.iter().any(|x| x.0 == *f),
                                    _ => false,
                                };
                                own && fields_of_var(cx, b)
                            }
                            _ => false,
                        }
                    }
                    let mut stmts = vec![];
                    let (lo, hi) = if !local && fields_of_var(self, r) {
                        let mut bind = |n: &str, e: Expr| {
                            if matches!(e, Expr::Lit(..)) || rg_end.is_none() && n == "__exr_drain_hi" {
                                return e;
                            }
                            stmts.push(Stmt::Let(Pat::Ident(false, false, n.to_string(), None), None, Some(e), None, Default::default()));
                            path_expr(n)
                        };
                        (bind("__exr_drain_lo", lo), bind("__exr_drain_hi", hi))
                    } else {
                        (lo, hi)
                    };
                    let call: Expr = mcall(recv, m, vec![lo, hi]);
                    let e: Expr = if local {
                        call
                    } else {
                        let init = Expr::Ref(true, Box::new(Expr::Paren(Box::new(r.clone()))));
                        stmts.push(Stmt::Let(Pat::Ident(false, false, "__exr_drain_recv".to_string(), None), None, Some(init), None, Default::default()));
                        stmts.push(Stmt::Expr(call, false));
                        Expr::Block(None, false, crate::parse::Block { stmts, spos: Default::default() })
                    };
                    return self.lowered(e, None).map(Some);
                }
            }
            // A computed range is evaluated once and passed intact to
            // RangeBounds. Keep literal ranges on the temporary-aware path.
            if !matches!(strip_paren(&mc_args[0]), Expr::Range(..))
                && let Some(Ty::Struct(sid)) = self.peek(mc_recv).map(|t| self.strip_refs(t))
                && self.vec_fields(sid).is_some() && self.std_struct_name(sid) == "Vec"
            {
                let mut call = mc.clone();
                let Expr::MethodCall(_, method, _, _, _) = &mut call else { unreachable!() };
                *method = "__drain_range".into();
                let call = self.keep_expr(call);
                return self.expr(call, expected).map(Some);
            }
        }
        // `v[..n].sort()`: a range index is borrowed automatically
        // A place of slice type is borrowed with the mutability of the method's receiver.
        if let Some((f, m)) = slice_fn
            && (matches!(strip_paren(mc_recv), Expr::Index(_, index, _) if matches!(&**index, Expr::Range(..)))
                || matches!(self.peek(mc_recv), Some(Ty::Slice(_))))
        {
            if m {
                self.bk_mut_use(mc_recv);
            }
            let receiver = self.keep_expr(Expr::Ref(m, Box::new(mc_recv.clone())));
            let (v, t) = self.expr(receiver, None)?;
            let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
            let id = self.prog.index[f];
            if self.prog.sigs[id as usize].is_unsafe {
                self.check_unsafe_op(&name, expr_start(mc))?;
            }
            let args: Vec<&Expr> = mc_args.iter().collect();
            let tf = (!mc_tf.is_empty()).then_some(mc_tf.as_slice());
            return self.call_fn(id, Some((v, t)), &args, tf, None, SP).map(Some);
        }
        let Some(mut rt) = self.peek(&*mc_recv) else {
            return Ok(None);
        };
        // (a value is never of an unsized type: even when recorded as `[T]` / `str`, it is actually a reference (`tok(k).to_vec()`))
        if matches!(rt, Ty::Slice(_) | Ty::Str) {
            rt = Ty::Ref(false, intern(rt));
        }
        // (and through Boxes and std's Rc and Arc, `b.to_uppercase()` of a `Box<String>` or an `Rc<String>`: the String's
        // place, `(*b)`, one deref for each reference, Box and Rc on the way, is the receiver of its `as_str()` below)
        // (the cheap tests first, of the struct's base b: this runs at each method call of a struct)
        let rc_string = |s: u32| {
            self.prog.structs[s as usize].args.first().copied()
                .filter(|a| matches!(a, Ty::Struct(x) if self.std_struct_name(*x) == "String"))
                .filter(|_| self.prog.self_method(s, &name).is_none())
        };
        // (or a struct of the program's whose Deref reaches a String, `Logged<String>`'s `to_uppercase()`, of no
        // method of the name of its own: rustc's probe goes on through the deref)
        let user_deref = |s: u32, b: u32| {
            let user = self.prog.struct_item.get(b as usize).is_some_and(|&i| i < self.prog.prelude_from);
            (user && self.prog.has_deref(b) && self.prog.self_method(s, &name).is_none() && self.prog.self_default_method(s, &name).is_none())
                .then(|| self.deref_target(s))
                .flatten()
        };
        let (mut string_rt, mut layers, mut boxed) = (rt, 0, false);
        loop {
            let next = match string_rt {
                Ty::Ref(_, i) if !string_rt.is_fat() => Some((*i, false)),
                Ty::Box(i) if !string_rt.is_fat() => Some((*i, true)),
                Ty::Struct(s) if layers < 8 => {
                    let b = self.prog.base_of(s);
                    if self.prog.is_prelude_rc(b) { rc_string(s) } else { user_deref(s, b) }.map(|a| (a, true))
                }
                _ => None,
            };
            let Some((inner, owner)) = next else { break };
            string_rt = inner;
            boxed |= owner;
            layers += 1;
        }
        while let Ty::Ref(_, i) = rt {
            if rt.is_fat() {
                break;
            }
            rt = *i;
        }
        // Follow an owning pointer to a borrowed string, e.g. Box<&str>.
        if boxed && matches!(string_rt, Ty::Ref(_, Ty::Str))
            && (matches!(name.as_str(), "contains" | "split_whitespace" | "len" | "is_empty")
                || self.prog.index.contains_key(&format!("__exr_str_{}", crate::prelude::str_method_name(&name))))
        {
            let mut receiver = Expr::Paren(Box::new(mc_recv.clone()));
            for _ in 0..layers {
                receiver = Expr::Unary("*".into(), Box::new(receiver), Default::default());
            }
            let mut call = mc.clone();
            if let Expr::MethodCall(r, ..) = &mut call { **r = receiver; }
            let call = self.keep_expr(call);
            return self.str_method(call);
        }
        // Methods of String that String itself does not have (split etc.) are &str's methods
        if let st @ Ty::Struct(sid) = if boxed { string_rt } else { rt } {
            let rt = st;
            let sd = &self.prog.structs[sid as usize];
            let str_method = crate::prelude::str_method_name(&name);
            if sd.base.is_none()
                && sd.name == "String"
                && self.prog.self_method(sid, &name).is_none()
                && (matches!(
                    name.as_str(),
                    "split" | "split_whitespace" | "lines" | "trim" | "starts_with" | "ends_with" | "contains"
                        | "find" | "chars"
                ) || self.prog.index.contains_key(&format!("__exr_str_{str_method}"))
                    // (a trait's method for str, the program's or the prelude's (`__PathExt`'s `to_string_lossy` of an
                    // OsString, which is a String here): through the deref, as rustc's probe reaches it (#256))
                    || self.prog.prim_method(Ty::Str, &name).is_some_and(|id| self.prog.sigs[id as usize].has_self
                        // (not a blanket impl's method whose bounds hold of the String itself, `impl<T: ?Sized +
                        // ToTokens> Spanned for T` (quote): rustc's probe takes it at the String, Self = String)
                        && !self.blanket_holds_of(id, rt)
                        // (nor one of a trait that the String has an impl of, whose default method is the String's own)
                        && !self.own_default_method(sid, &name)
                        // The primitive lookup can return a different blanket method with the same name.
                        && !(self.prog.blanket_all.contains_key(&name)
                            && self.prog.self_default_method(sid, &name)
                                .is_some_and(|candidate| self.blanket_holds_of(candidate, rt)))))
            {
                let deref_recv;
                let r = if boxed {
                    let mut place = Expr::Paren(Box::new(mc_recv.clone()));
                    for _ in 0..layers {
                        place = Expr::Unary("*".into(), Box::new(place), crate::parse::Span::default());
                    }
                    deref_recv = place;
                    &deref_recv
                } else {
                    &*mc_recv
                };
                // OsString is stored as String. The prelude's OsStr conversion
                // may return a borrowed Cow pointing at that storage.
                let borrowed_cow = name == "to_string_lossy" && self.prog.prim_method(Ty::Str, &name)
                    .is_some_and(|id| self.prog.item_of[id as usize].is_some_and(|i| i >= self.prog.prelude_from));
                if borrowed_cow || str_method != name || matches!(name.as_str(), "char_indices" | "encode_utf16" | "escape_debug" | "escape_default") {
                    self.bk_builtin_recv(mc, r, false, true);
                }
                // These iterators retain the loan of the String and of an explicitly borrowed temporary.
                if matches!(name.as_str(), "char_indices" | "encode_utf16") && self.bk_on() {
                    let source = match strip_paren(r) {
                        Expr::Ref(_, source) => &**source,
                        _ => r,
                    };
                    self.bk_builtin_temp_borrow(mc, source, rt);
                }
                let mutable = matches!(name.as_str(), "make_ascii_uppercase" | "make_ascii_lowercase");
                if mutable && self.std_struct_name(sid) != "String" {
                    return Ok(None);
                }
                if mutable {
                    self.bk_mut_rvalue(r, Some(Ty::Unit), false, expr_start(r));
                }
                let call = Expr::MethodCall(
                    Box::new(self.string_text(Expr::Paren(Box::new(r.clone())), mutable)),
                    mc_name.clone(),
                    mc_tf.clone(),
                    mc_args.clone(), crate::parse::Span::default()
                );
                let e: &Expr = self.keep_expr(call);
                // (a call that named its trait keeps it on the str: `Debug::fmt(&msg, f)` of a String is str's Debug, not the
                // `fmt` of whichever of Display / Debug is in scope (serde_yaml's error.rs, which imports both))
                let named = self.explicit_trait.as_ref().filter(|(m, _)| *m == name).map(|(_, tr)| tr.clone());
                if let Some(tr) = named {
                    self.explicit_traits.insert(e as *const Expr as usize, tr);
                }
                // (copy the type that type inference recorded for the original call onto the rebuilt node too: the T of `t.parse()`)
                if let Some(&t) = self.lets.get(&(mc as *const Expr as usize)) {
                    self.lets.insert(e as *const Expr as usize, t);
                }
                // Record the borrow type and the original receiver's type on the rebuilt nodes.
                if let Expr::MethodCall(nm_recv, _, _, _, _) = e {
                    let a = &**nm_recv as *const Expr as usize;
                    self.lets.insert(a, Ty::Ref(mutable, intern(Ty::Str)));
                    if let Expr::MethodCall(inner_recv, _, _, _, _) = &**nm_recv {
                        let b = &**inner_recv as *const Expr as usize;
                        self.lets.insert(b, rt);
                        if let Expr::Paren(pp) = &**inner_recv {
                            let c = &**pp as *const Expr as usize;
                            self.lets.insert(c, rt);
                        }
                    }
                }
                let r = self.expr(e, None).map(Some);
                if let Ok(Some((_, Ty::Struct(sid)))) = &r
                    && name == "split"
                    && self.prog.structs[self.prog.base_of(*sid) as usize].name == "SplitChars"
                {
                    self.rg_alias_call(e, mc);
                }
                // (a result that holds references (`s.trim()`, `s.split(' ')`, `s.strip_prefix('a')`) holds the loan of
                // `s.as_str()`: the call's own, for what its value holds directly (bk_direct: a format argument held
                // while a later one clears s, a `break s.trim()`). Not `parse`'s, a `FromStr` value that need not
                // borrow it)
                if self.bk_on()
                    && name != "parse"
                    && let Ok(Some((_, t))) = &r
                    && super::borrowck::has_refs(self.prog, *t, 0)
                    && let Expr::MethodCall(nm_recv, _, _, _, _) = e
                    && let Some(ln) = self.bk.loan_of.remove(&(&**nm_recv as *const Expr as usize))
                {
                    self.bk.loan_of.entry(mc as *const Expr as usize).or_insert(ln);
                }
                return r;
            }
        }
        if name == "each_mut" && matches!(rt, Ty::Array(..))
            && mc_args.is_empty() && mc_tf.is_empty()
            && let Some(&helper) = self.prog.index.get("__exr_array_each_mut")
        {
            let mut place = mc_recv.clone();
            let mut ty = self.peek(mc_recv).unwrap();
            while let Ty::Ref(_, inner) = ty {
                place = Expr::Unary("*".into(), Box::new(place), Default::default());
                ty = *inner;
            }
            let receiver = self.keep_expr(Expr::Ref(true, Box::new(place)));
            return self.call_fn(helper, None, &[receiver], None, expected, SP).map(Some);
        }
        if name == "each_ref" && matches!(rt, Ty::Array(..))
            && mc_args.is_empty() && mc_tf.is_empty()
            && let Some(&helper) = self.prog.index.get("__exr_array_each_ref")
        {
            self.bk_builtin_recv(mc, mc_recv, false, true);
            self.index_owns = true;
            let (address, _, _) = self.indexable(mc_recv)?;
            let receiver = (address, Ty::Ref(false, intern(rt)));
            return self.call_fn(helper, Some(receiver), &[], None, expected, SP).map(Some);
        }
        // (a Vec too, as a slice when Vec itself has no method of that name: `v.copy_from_slice(..)`)
        let vec_slice = matches!(rt, Ty::Struct(sid) if self.vec_fields(sid).is_some() && self.prog.self_method(sid, &name).is_none());
        if let (Some((f, m)), true) = (slice_fn, vec_slice || matches!(rt, Ty::Array(..) | Ty::Ref(_, Ty::Slice(_)))) {
            if let Some(&id) = self.prog.index.get(f) {
                if self.prog.sigs[id as usize].is_unsafe {
                    self.check_unsafe_op(&name, expr_start(mc))?;
                }
                // (E0596: a `&mut self` method of a slice through a `&[T]`, `s.split_at_mut_checked(1)` / `s.sort()`, as
                // `get_mut`'s)
                if m && matches!(rt, Ty::Ref(false, Ty::Slice(_))) {
                    return Err(self.at(expr_start(&mc_recv), MUT_THROUGH_SHARED.to_string()));
                }
                // Make the receiver `&[T]` / `&mut [T]`, and pass the arguments (closures too) as the original expressions
                // (not through a reference (`s.sort()` of `s: &mut [i32]` needs no `mut s`)
                if m && is_place_expr(&*mc_recv) && !matches!(rt, Ty::Ref(..)) {
                    self.bk_mut_use(&*mc_recv);
                }
                // (an array's receiver is borrowed (autoref), and a result that borrows from self holds the loan:
                // `let it = a.first(); a[0] = 5;` is E0506, as for any `&self` method)
                if matches!(rt, Ty::Array(..)) {
                    let flows = self.bk_on() && self.bk_ret_from(id, 0);
                    self.bk_builtin_recv(mc, mc_recv, m, flows);
                }
                // Chunk, aligned and split views borrow the backing storage from any slice receiver.
                let view = !matches!(rt, Ty::Array(..))
                    && matches!(f, "__exr_slice_as_chunks" | "__exr_slice_as_chunks_mut" | "__exr_slice_as_rchunks" | "__exr_slice_as_rchunks_mut"
                        | "__exr_slice_align_to" | "__exr_slice_align_to_mut"
                        | "__exr_slice_last_chunk" | "__exr_slice_first_chunk_mut" | "__exr_slice_last_chunk_mut" | "__exr_slice_split_first_mut" | "__exr_slice_split_last_mut" | "__exr_slice_split_mut");
                if view {
                    self.bk_builtin_recv(mc, mc_recv, m, true);
                } else if m && !matches!(rt, Ty::Array(..)) {
                    self.bk_mut_builtin_recv(mc_recv);
                }
                if !matches!(rt, Ty::Array(..)) && matches!(f, "__exr_slice_strip_prefix" | "__exr_slice_strip_suffix") {
                    self.bk_slice_view(mc, mc_recv, false);
                }
                // A split iterator also keeps the borrow of a Vec's storage across the slice coercion.
                if vec_slice && matches!(f, "__exr_slice_split" | "__exr_slice_rsplit" | "__exr_slice_split_inclusive") {
                    self.bk_builtin_recv(mc, mc_recv, false, true);
                    if self.bk_on() {
                        self.bk_builtin_temp_borrow(mc, mc_recv, rt);
                    }
                }
                let (base, len, elem) = self.indexable(&*mc_recv)?;
                let base = if vec_slice { self.slice_non_null_data(base, elem) } else { base };
                let (fat, st) = (self.make_fat_v(base, len), Ty::Ref(m, intern(Ty::Slice(intern(elem)))));
                let args: Vec<&Expr> = mc_args.iter().collect();
                // (`split_first_chunk::<16>()`: the turbofish goes from the first type parameter of the prelude fn)
                let tf: Option<&[crate::parse::GArg]> = (!mc_tf.is_empty()).then_some(&mc_tf[..]);
                let result = if matches!(f, "__exr_slice_align_to" | "__exr_slice_align_to_mut") {
                    if mc_tf.len() > 1 {
                        return err(expr_start(mc), format!("method takes 1 generic argument but {} generic arguments were supplied (E0107)", mc_tf.len()));
                    }
                    let result = expected.or_else(|| self.lets.get(&(mc as *const Expr as usize)).copied());
                    let target = match mc_tf.as_slice() {
                        [GArg::Ty(ty)] if !matches!(ty, crate::parse::Ty::Infer) => Some(self.parse_ty(ty)?),
                        _ => result.and_then(|ty| {
                            let Ty::Struct(tuple) = ty else { return None };
                            let (Ty::Ref(_, Ty::Slice(element)), _) = self.prog.field(tuple, "1")? else { return None };
                            Some(**element)
                        }),
                    };
                    if let Some(target) = target && self.prog.maybe_unsized(target) {
                        return err(expr_start(mc), format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(target)));
                    }
                    result
                } else if matches!(f, "__exr_slice_last_chunk" | "__exr_slice_first_chunk" | "__exr_slice_first_chunk_mut" | "__exr_slice_last_chunk_mut" | "__exr_slice_split_first_chunk" | "__exr_slice_split_last_chunk") {
                    expected.or_else(|| self.lets.get(&(mc as *const Expr as usize)).copied())
                } else if tf.is_none()
                    && matches!(f, "__exr_slice_as_chunks" | "__exr_slice_as_chunks_mut" | "__exr_slice_as_rchunks" | "__exr_slice_as_rchunks_mut")
                {
                    self.lets.get(&(mc as *const Expr as usize)).copied()
                } else {
                    None
                };
                return self.call_fn(id, Some((fat, st)), &args, tf, result, SP).map(Some);
            }
        }
        // (`b.hash(state)` of a `Box<str>` / `Box<[T]>`, also a derived Hash's of its field (gimli's `Operation::
        // ImplicitValue(Box<[u8]>)`) and a generic body's: std's `impl Hash for Box<T>` hashes the referent, as
        // `(&**b).hash(state)`)
        if name == "hash" && mc_tf.is_empty() && mc_args.len() == 1
            && let Ty::Box(target @ (Ty::Str | Ty::Slice(_))) = rt
            && let Some(id) = self.prog.trait_fn_for("Hash", "hash", *target)
        {
            let mut refs = 0;
            let mut t = self.peek(mc_recv);
            while let Some(Ty::Ref(_, i)) = t {
                refs += 1;
                t = Some(*i);
            }
            let mut inner = Expr::Paren(Box::new(Expr::clone(mc_recv)));
            for _ in 0..=refs {
                inner = Expr::Unary("*".into(), Box::new(inner), crate::parse::Span::default());
            }
            let receiver = self.keep_expr(Expr::Ref(false, Box::new(inner)));
            let (v, t) = self.expr(receiver, None)?;
            let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
            // (a value of an unsized type is its reference)
            let t = if matches!(t, Ty::Str | Ty::Slice(_)) { Ty::Ref(false, intern(t)) } else { t };
            let args: Vec<&Expr> = mc_args.iter().collect();
            return self.call_fn(id, Some((v, t)), &args, None, None, SP).map(Some);
        }
        // (`p.hash(state)` of a raw pointer or a fn pointer, also a derived Hash's of its field: std's impls, which write
        // its address (and a fat one's metadata) by the hasher's `write_usize`. It was "no method `hash` on type `fn()`")
        if name == "hash" && matches!(rt, Ty::Ptr(..) | Ty::Fn(_)) && mc_tf.is_empty() && mc_args.len() == 1
            && self.prog.prim_method(rt, "hash").is_none() && self.prog.index.contains_key("__exr_addr_hash")
        {
            return self.addr_hash(mc_recv, rt, &mc_args[0]).map(Some);
        }
        let elem = match rt {
            Ty::Array(t, _) => *t,
            Ty::Ref(_, Ty::Slice(t)) => **t,
            // &str has the same representation as [u8]
            Ty::Ref(false, Ty::Str) if matches!(mc, Expr::MethodCall(_, m, ..) if m == "try_into") => {
                if let Some(v) = self.str_try_into(mc, expected)? {
                    return Ok(Some(v));
                }
                return self.str_method(mc);
            }
            Ty::Ref(_, Ty::Str) => return self.str_method(mc),
            Ty::Ptr(_, t) => return self.ptr_method(mc, rt, *t),
            t if t.is_float() => {
                let r = self.float_method(mc, t)?;
                // (`x.sin_cos()`: the prelude's `__exr_f64_<m>`)
                let pre = if t == Ty::F32 { "__exr_f32_" } else { "__exr_f64_" };
                if r.is_none() && name == "sin_cos" && self.prog.index.contains_key(&format!("{pre}{name}")) {
                    if let Expr::MethodCall(_, _, tf, margs, sp) = mc {
                        if !tf.is_empty() {
                            return err(sp.at, format!("method takes 0 generic arguments but {} generic arguments were supplied (E0107)", tf.len()));
                        }
                        if !margs.is_empty() {
                            return err(sp.at, format!("this method takes 0 arguments but {} arguments were supplied (E0061)", margs.len()));
                        }
                    }
                    let (v, vt) = self.expr(&*mc_recv, None)?;
                    let Some(mut v) = v else { return Ok(Some((None, Ty::Never))) };
                    let mut vt = vt;
                    while let Ty::Ref(_, i) = vt {
                        v = self.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), v, 0);
                        vt = *i;
                    }
                    return self.helper_method(pre, &name, mc, (v, t));
                }
                return Ok(r);
            }
            t if t.is_int() || t == Ty::Bool || t == Ty::Char => {
                // (`b.escape_ascii()` of a u8: the prelude's `__exr_u8_<m>`)
                if t == Ty::U8 && self.prog.index.contains_key(&format!("__exr_u8_{name}")) {
                    let (v, vt) = self.expr(&*mc_recv, None)?;
                    let Some(mut v) = v else { return Ok(Some((None, Ty::Never))) };
                    let mut vt = vt;
                    while let Ty::Ref(_, i) = vt {
                        v = self.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), v, 0);
                        vt = *i;
                    }
                    return self.helper_method("__exr_u8_", &name, mc, (v, Ty::U8));
                }
                let r = self.int_method(mc, t)?;
                // `is_alphabetic` / `to_digit` etc. of char: the prelude's `__exr_char_<m>`
                if r.is_none() && t == Ty::Char && self.prog.index.contains_key(&format!("__exr_char_{name}")) {
                    let (v, vt) = self.expr(&*mc_recv, None)?;
                    let Some(mut v) = v else { return Ok(Some((None, Ty::Never))) };
                    let mut vt = vt;
                    while let Ty::Ref(_, i) = vt {
                        v = self.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), v, 0);
                        vt = *i;
                    }
                    return self.helper_method("__exr_char_", &name, mc, (v, Ty::Char));
                }
                return Ok(r);
            }
            _ => return Ok(None),
        };
        // Auto-borrow of an array or slice element is still a borrow of its static.
        if self.prog.any_immutable_static && self.takes_mut_self(rt, &name)
            && let Some((n, _)) = self.immutable_static_place(mc_recv)
        {
            return err(expr_start(mc_recv), format!("cannot borrow as mutable, as `{n}` is an immutable static item (E0596)"));
        }
        let args: Vec<&Expr> = mc_args.iter().collect();
        let opt = |this: &Self, t: Ty| -> R<Ty> {
            let ob = *this
                .prog
                .struct_index
                .get("Option")
                .ok_or("Option is not available")?;
            Ok(Ty::Struct(this.prog.instantiate(ob, vec![t])?))
        };
        match name.as_str() {
            // `xs.iter()` / `xs.iter_mut()` as a value: the prelude's Iter / IterMut
            "iter" | "iter_mut" if self.prog.index.contains_key("__exr_slice_iter") || name == "iter_mut" => {
                let m = name == "iter_mut";
                // (an array's receiver is borrowed, and the iterator holds the loan: `let it = a.iter(); a[0] = 5;` is
                // E0506, an iterator of a parameter's array returned as `impl Iterator` before 2024 E0700)
                if matches!(rt, Ty::Array(..)) {
                    self.bk_builtin_recv(mc, mc_recv, m, true);
                } else if m {
                    self.bk_mut_builtin_recv(mc_recv);
                }
                let (base, len, elem) = self.indexable(&*mc_recv)?;
                let fat = self.make_fat_v(base, len);
                let f = if m { "__exr_slice_iter_mut" } else { "__exr_slice_iter" };
                self.call_named(f, vec![elem], &[(fat, Ty::Ref(m, intern(Ty::Slice(intern(elem)))))], SP)
                    .map(Some)
            }
            "len" | "is_empty" => {
                // (a constant array's length, from its type: its value is not built (`TEST_DATA.len()` of a 32 MiB
                // `[u8; N]` would be on the stack))
                if let (Ty::Array(_, n), Some(_)) = (rt, self.const_of(&*mc_recv)) {
                    if n < crate::types::CONST_LEN_BASE {
                        let len = self.b.ins().iconst(types::I64, n as i64);
                        let c = if name == "len" { (len, Ty::Usize) } else { (self.b.ins().icmp_imm_u(IntCC::Equal, len, 0), Ty::Bool) };
                        return Ok(Some((Some(c.0), c.1)));
                    }
                }
                let (_, len, _) = self.indexable(&*mc_recv)?;
                if name == "len" {
                    Ok(Some((Some(len), Ty::Usize)))
                } else {
                    let c = self.b.ins().icmp_imm_u(IntCC::Equal, len, 0);
                    Ok(Some((Some(c), Ty::Bool)))
                }
            }
            // `s.try_into()`: Ok([T; N]) if the length is N (copying the elements)
            "try_into" if args.is_empty() => {
                let hint = self.try_into_hint.take();
                let rt = self.lets.get(&(mc as *const Expr as usize)).copied().or_else(|| self.result_of(hint?, "TryFromSliceError"));
                let Some(Ty::Struct(rs)) = rt else {
                    return err(SP, "cannot infer the target type of `try_into`");
                };
                let Some(&dt) = self.prog.structs[rs as usize].args.first() else {
                    return err(SP, "cannot infer the target type of `try_into`");
                };
                // (`&s[..]` → `&[T; N]` / `&mut [T; N]` stays a reference (no copy))
                let (target, n, by_ref) = match dt {
                    Ty::Array(target, n) => (*target, n, false),
                    Ty::Ref(_, Ty::Array(target, n)) => (**target, *n, true),
                    _ => return err(SP, "`try_into` on a slice is only supported into arrays"),
                };
                let (base, len, elem) = self.indexable(&*mc_recv)?;
                self.same(SP, elem, target)?;
                if !by_ref && !self.bk_ty(elem).0 {
                    return err(SP, "converting a slice to an owned array requires Copy elements");
                }
                let out = self.temp(Ty::Struct(rs));
                let vs = &self.prog.structs[rs as usize].variants;
                let okv = vs.iter().position(|v| v.name == "Ok").unwrap();
                let errv = vs.iter().position(|v| v.name == "Err").unwrap();
                let off = vs[okv].fields[0].2;
                let c = self.b.ins().icmp_imm_u(IntCC::Equal, len, n as i64);
                let yes = self.b.create_block();
                let no = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(c, yes, &[], no, &[]);
                self.b.switch_to_block(yes);
                self.store_tag(out, rs, okv);
                if by_ref {
                    self.b.ins().store(mf(), base, out, off as i32);
                } else {
                    let dst = self.addr_plus(out, off as i32);
                    self.copy(dst, base, dt);
                }
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(no);
                self.store_tag(out, rs, errv);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
                Ok(Some((Some(out), Ty::Struct(rs))))
            }
            // `s.get(a..b)` / `get_mut`: Some(&s[a..b]) if the range is inside
            "get" | "get_mut" if matches!(args.first(), Some(Expr::Range(..))) || args.first().is_some_and(|a| self.range_of_value(a).is_some()) => {
                let Some(rg) = args.first().copied() else { unreachable!() };
                let rg: &Expr = match rg {
                    Expr::Range(..) => rg,
                    a => {
                        let r = self.range_of_value(a).unwrap_or_else(|| a.clone());
                        self.keep_expr(r)
                    }
                };
                // (E0596 for `get_mut(a..b)` through a `&[T]`, as for an element's)
                if name == "get_mut" && matches!(self.peek(&*mc_recv), Some(Ty::Ref(false, _))) {
                    return Err(self.at(expr_start(&mc_recv), MUT_THROUGH_SHARED.to_string()));
                }
                self.bk_slice_view(mc, mc_recv, name == "get_mut");
                let (base, len, elem) = self.indexable(&*mc_recv)?;
                let (lo, hi) = self.range_bounds(rg, len)?;
                // (`..=usize::MAX`: its end + 1 wraps to 0; None, as the str's get)
                let (lo, hi) = if matches!(rg, Expr::Range(_, Some(_), true)) {
                    let wrapped = self.b.ins().icmp_imm_u(IntCC::Equal, hi, 0);
                    let one = self.b.ins().iconst(types::I64, 1);
                    (self.b.ins().select(wrapped, one, lo), hi)
                } else {
                    (lo, hi)
                };
                let m = name == "get_mut";
                let st = Ty::Ref(m, intern(Ty::Slice(intern(elem))));
                let ot = opt(self, st)?;
                let Ty::Struct(oi) = ot else { unreachable!() };
                let out = self.temp(ot);
                // (an error, not a panic: a panic here ended `zago check` of all of gpui's graph)
                let vpos = |this: &Self, n: &str| this.prog.structs[oi as usize].variants.iter().position(|v| v.name == n)
                    .ok_or_else(|| format!("`{}` has no variant `{n}`", this.prog.structs[oi as usize].name));
                let (some_vi, none_vi) = (vpos(self, "Some")?, vpos(self, "None")?);
                let c1 = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, lo, hi);
                let c2 = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, hi, len);
                let c = self.b.ins().band(c1, c2);
                let inb = self.b.create_block();
                let outb = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(c, inb, &[], outb, &[]);
                self.b.switch_to_block(inb);
                self.store_tag(out, oi, some_vi);
                let base = self.vec_data(&*mc_recv, base, elem);
                let p = self.elem_addr(base, lo, elem);
                let n = self.b.ins().isub(hi, lo);
                let fat = self.make_fat_v(p, n);
                let off = self.prog.structs[oi as usize].variants[some_vi].fields[0].2;
                let dst = self.addr_plus(out, off as i32);
                self.copy(dst, fat, st);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(outb);
                self.store_tag(out, oi, none_vi);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
                Ok(Some((Some(out), ot)))
            }
            "get" | "get_mut" | "first" | "last" | "first_mut" | "last_mut" => {
                // (E0596: a `&mut` of an element through a `&[T]`; a mutable borrow of an array local, for its `mut`)
                if name.ends_with("_mut") {
                    if matches!(self.peek(&*mc_recv), Some(Ty::Ref(false, _))) {
                        return Err(self.at(expr_start(&mc_recv), MUT_THROUGH_SHARED.to_string()));
                    }
                    if is_place_expr(&*mc_recv) && !matches!(rt, Ty::Ref(..)) {
                        self.bk_mut_use(&*mc_recv);
                    }
                }
                // (an array's element borrowed through it: `let r = a.first(); a[0] = 5;` is E0506)
                if matches!(rt, Ty::Array(..)) {
                    self.bk_builtin_recv(mc, mc_recv, name.ends_with("_mut"), true);
                }
                let (base, len, elem) = self.indexable(&*mc_recv)?;
                let i = match name.as_str() {
                    "first" | "first_mut" => self.b.ins().iconst(types::I64, 0),
                    "last" | "last_mut" => self.b.ins().iadd_imm_s(len, -1),
                    _ => {
                        let Some(a) = args.first() else {
                            return err(SP, "get needs an index");
                        };
                        let (v, t) = self.expr(a, Some(Ty::Usize))?;
                        self.same(SP, t, Ty::Usize)?;
                        v.unwrap()
                    }
                };
                let rty = Ty::Ref(name.ends_with("_mut"), intern(elem));
                let ot = opt(self, rty)?;
                let Ty::Struct(oi) = ot else { unreachable!() };
                let out = self.temp(ot);
                let vpos = |this: &Self, n: &str| {
                    this.prog.structs[oi as usize]
                        .variants
                        .iter()
                        .position(|v| v.name == n)
                        .ok_or_else(|| format!("`{}` has no variant `{n}`", this.prog.structs[oi as usize].name))
                };
                let (some_vi, none_vi) = (vpos(self, "Some")?, vpos(self, "None")?);
                let inb = self.b.create_block();
                let outb = self.b.create_block();
                let done = self.b.create_block();
                // even if len - 1 is negative (empty), the unsigned comparison makes it out of range
                let c = self.b.ins().icmp(IntCC::UnsignedLessThan, i, len);
                self.b.ins().brif(c, inb, &[], outb, &[]);
                self.b.switch_to_block(inb);
                self.store_tag(out, oi, some_vi);
                let addr = self.elem_addr(base, i, elem);
                let off = self.prog.structs[oi as usize].variants[some_vi].fields[0].2;
                self.b.ins().store(mf(), addr, out, off as i32);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(outb);
                self.store_tag(out, oi, none_vi);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
                Ok(Some((Some(out), ot)))
            }
            "swap" => {
                self.bk_mut_builtin_recv(mc_recv);
                let (base, len, elem) = self.indexable(&*mc_recv)?;
                let [a1, a2] = args[..] else {
                    return err(SP, "swap needs two indices");
                };
                let (i, _) = self.expr(a1, Some(Ty::Usize))?;
                let (j, _) = self.expr(a2, Some(Ty::Usize))?;
                let (i, j) = (i.unwrap(), j.unwrap());
                let c1 = self.b.ins().icmp(IntCC::UnsignedLessThan, i, len);
                self.panic_unless(c1);
                let c2 = self.b.ins().icmp(IntCC::UnsignedLessThan, j, len);
                self.panic_unless(c2);
                let pi = self.elem_addr(base, i, elem);
                let pj = self.elem_addr(base, j, elem);
                let tmp = self.temp(elem);
                let (vi, _) = self.read(Place::Mem(pi, 0, elem));
                let (vj, _) = self.read(Place::Mem(pj, 0, elem));
                self.write(Place::Mem(tmp, 0, elem), vi);
                let (vt, _) = self.read(Place::Mem(tmp, 0, elem));
                self.write(Place::Mem(pi, 0, elem), vj);
                self.write(Place::Mem(pj, 0, elem), vt);
                Ok(Some((None, Ty::Unit)))
            }
            "contains" => {
                if !(elem.is_int() || matches!(elem, Ty::Bool | Ty::Char)) {
                    if let Some(&id) = self.prog.index.get("__exr_slice_contains") {
                        let (base, len, elem) = self.indexable(&*mc_recv)?;
                        let fat = self.make_fat_v(base, len);
                        let st = Ty::Ref(false, intern(Ty::Slice(intern(elem))));
                        return self.call_fn(id, Some((fat, st)), &args, None, None, SP).map(Some);
                    }
                    return err(
                        SP,
                        "contains is only supported for integer / bool / char elements",
                    );
                }
                let (base, len, elem) = self.indexable(&*mc_recv)?;
                let Some(a) = args.first() else {
                    return err(SP, "contains needs an argument");
                };
                let (x, xt) = self.expr(a, Some(Ty::Ref(false, intern(elem))))?;
                self.same(SP, xt, Ty::Ref(false, intern(elem)))?;
                let xv = self
                    .b
                    .ins()
                    .load(clif_ty(elem).unwrap(), mf(), x.unwrap(), 0);
                let i = self.b.declare_var(types::I64);
                let z = self.b.ins().iconst(types::I64, 0);
                self.b.def_var(i, z);
                let head = self.b.create_block();
                let body = self.b.create_block();
                let done = self.b.create_block();
                let res = self.b.append_block_param(done, types::I8);
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                let iv = self.b.use_var(i);
                let c = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, len);
                let f0 = self.b.ins().iconst(types::I8, 0);
                self.b.ins().brif(c, body, &[], done, &[f0]);
                self.b.switch_to_block(body);
                let addr = self.elem_addr(base, iv, elem);
                let ev = self.b.ins().load(clif_ty(elem).unwrap(), mf(), addr, 0);
                let eq = self.b.ins().icmp(IntCC::Equal, ev, xv);
                let nx = self.b.ins().iadd_imm_s(iv, 1);
                self.b.def_var(i, nx);
                let t1 = self.b.ins().iconst(types::I8, 1);
                self.b.ins().brif(eq, done, &[t1], head, &[]);
                self.b.switch_to_block(done);
                Ok(Some((Some(res), Ty::Bool)))
            }
            "as_ptr" | "as_mut_ptr" => {
                if name == "as_mut_ptr" {
                    self.bk_mut_builtin_recv(mc_recv);
                }
                let (base, _, elem) = self.indexable(&*mc_recv)?;
                let data = if matches!(rt, Ty::Ref(_, Ty::Slice(_))) {
                    self.slice_non_null_data(base, elem)
                } else {
                    base
                };
                Ok(Some((
                    Some(data),
                    Ty::Ptr(name == "as_mut_ptr", intern(elem)),
                )))
            }
            // (`r.into_iter()` with r: `&[T; N]` / `&[T]` (a generic fn's `I: IntoIterator`): `r.iter()`; `r.iter_mut()`
            // of a `&mut` one)
            "into_iter"
                if matches!(self.peek(mc_recv), Some(Ty::Ref(false, Ty::Array(..) | Ty::Slice(_))))
                    && self.prog.index.contains_key("__exr_slice_iter") =>
            {
                let e: &Expr = self.keep_expr(mcall(Expr::Paren(Box::new(mc_recv.clone())), "iter", vec![]));
                self.expr(e, None).map(Some)
            }
            "into_iter"
                if matches!(self.peek(mc_recv), Some(Ty::Ref(true, Ty::Array(..) | Ty::Slice(_))))
                    && self.prog.index.contains_key("__exr_slice_iter_mut") =>
            {
                let e: &Expr = self.keep_expr(mcall(Expr::Paren(Box::new(mc_recv.clone())), "iter_mut", vec![]));
                self.expr(e, None).map(Some)
            }
            // (`[a, b].into_iter()` of values that need drop (`ts.extend([tt1, tt2])` of a generic `I: IntoIterator`):
            // moved into a Vec, whose into_iter yields them by value, as std's array IntoIter)
            "into_iter" if matches!(self.peek(mc_recv), Some(Ty::Array(e, _)) if self.needs_drop(*e)) =>
            {
                let e: &Expr = self.keep_expr(mcall(super::vec_from(Expr::Paren(Box::new(mc_recv.clone()))), "into_iter", vec![]));
                self.expr(e, None).map(Some)
            }
            "iter" | "iter_mut" | "into_iter" | "enumerate" | "rev" | "copied" | "cloned" => err(
                SP,
                format!("`.{name}()` is only supported directly in a `for` loop"),
            ),
            _ => Ok(None),
        }
    }

    /// Copy a str into a standard String via its prelude constructor.
    pub(crate) fn string_from_str(&mut self, value: Value, at: Sp) -> R<V> {
        let text = Ty::Ref(false, intern(Ty::Str));
        let constructor = ["String::from", "__p_String::from"].into_iter().find_map(|name| {
            let first = self.prog.index.get(name).into_iter().copied();
            let overloads = self.prog.overloads.get(name).into_iter().flatten().copied();
            first.chain(overloads).find(|&id| {
                let signature = &self.prog.sigs[id as usize];
                self.prog.item_of[id as usize].is_some_and(|item| item >= self.prog.std_items_from)
                    && signature.impl_trait.is_none()
                    && signature.params.as_slice() == [text]
            })
        });
        let Some(constructor) = constructor else { return err(at, "internal: missing String constructor for str") };
        self.call_fn_vals(constructor, &[(value, text)], at)
    }

    /// &str: len / is_empty / as_bytes / as_ptr (the representation is the same as &[u8])
    /// `"a".try_into()` into a String: std's blanket TryFrom over its `From<&str>`, which cannot fail (Infallible).
    /// The target is the expected or inferred Result's, or the unwrap's (try_into_hint)
    fn str_try_into(&mut self, mc: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let Expr::MethodCall(mc_recv, mc_name, mc_tf, mc_args, _) = mc else { return Ok(None) };
        if mc_name != "try_into" || !mc_args.is_empty() || !mc_tf.is_empty()
            || !(self.edition() >= 2021 || self.prog.use_names.contains("TryInto"))
            || !self.explicit_trait.as_ref().is_none_or(|(_, tr)| tr.rsplit("::").next() == Some("TryInto"))
        {
            return Ok(None);
        }
        let Some(&string) = self.prog.struct_index.get("String") else { return Ok(None) };
        let string = Ty::Struct(string);
        let to_string = |t: Ty| matches!(t, Ty::Struct(rs) if self.prog.structs[self.prog.base_of(rs) as usize].name == "Result"
            && self.prog.structs[rs as usize].args.first() == Some(&string));
        let target = expected.or_else(|| self.lets.get(&(mc as *const Expr as usize)).copied());
        if !(target.is_some_and(to_string) || target.is_none() && self.try_into_hint == Some(string)) {
            return Ok(None);
        }
        let Some(result) = self.result_of(string, "Infallible") else { return Ok(None) };
        self.try_into_hint = None;
        // (`String::from(s)`, a path no impl of the program's can take: a method call `s.to_owned()` would find a
        // trait of the program's with a `to_owned` for str first)
        let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
        let from = Expr::Path(None, crate::parse::Path { call_origin: None, global: false, segs: vec![seg("String"), seg("from")], pos: Default::default() });
        let owned = Expr::Call(Box::new(from), vec![Expr::Paren(mc_recv.clone())]);
        let ok: &Expr = self.keep_expr(Expr::Call(Box::new(path_expr("Ok")), vec![owned]));
        self.expr(ok, Some(result)).map(Some)
    }

    pub(crate) fn str_method(&mut self, mc: &Expr) -> R<Option<V>> {
        let Expr::MethodCall(mc_recv, mc_name, mc_tf, mc_args, _) = mc else { unreachable!() };
        let mc_recv: &Expr = mc_recv;
        let _ = (mc_name, mc_tf, mc_args);
        // (`a.eq(&b)` / `a.ne(b)`: PartialEq's, `a == b` of the strings; through `&&str` too, as a generic fn's
        // `self.expected.eq(&actual)` with T = &str. Before the receiver is evaluated: the comparison evaluates it)
        if matches!(mc_name.as_str(), "eq" | "ne") && mc_args.len() == 1 {
            let mut arg = mc_args[0].clone();
            let mut at = self.peek(&arg);
            while let Some(Ty::Ref(_, i @ Ty::Ref(..))) = at {
                arg = Expr::Unary("*".into(), Box::new(Expr::Paren(Box::new(arg))), crate::parse::Span::default());
                at = Some(*i);
            }
            if matches!(at, Some(Ty::Ref(_, Ty::Str))) {
                let op = if mc_name.as_str() == "eq" { "==" } else { "!=" };
                let e = Expr::Binary(op.into(), Box::new(Expr::Paren(Box::new(mc_recv.clone()))), Box::new(Expr::Paren(Box::new(arg))), crate::parse::Span::default());
                let e: &Expr = self.keep_expr(e);
                return self.expr(e, Some(Ty::Bool)).map(Some);
            }
        }
        let mutable = matches!(mc_name.as_str(), "make_ascii_uppercase" | "make_ascii_lowercase" | "as_bytes_mut" | "as_mut_ptr");
        // A receiver such as `self.0` can be a `str` place with DST metadata.
        let mc_recv = if self.is_string_deref(mc_recv) || self.peek(mc_recv) == Some(Ty::Str) {
            self.keep_expr(Expr::Ref(mutable, Box::new(mc_recv.clone())))
        } else {
            mc_recv
        };
        let from = self.bk_mark();
        let (v, mut t) = if matches!(mc_name.as_str(), "char_indices" | "encode_utf16") && self.bk_on() {
            // Keep loans created by the string view that the iterator borrows.
            let mark = self.bk.direct.len();
            super::borrowck::direct_temps(self.prog, mc_recv, &mut self.bk.direct);
            super::borrowck::direct_ref(self.prog, mc_recv, &mut self.bk.direct);
            let result = self.expr(mc_recv, None);
            self.bk.direct.truncate(mark);
            result?
        } else {
            self.expr(mc_recv, None)?
        };
        self.bk_autoderef(mc_recv, from);
        let Some(mut fat) = v else {
            return Ok(Some((None, Ty::Never)));
        };
        // `&&&str` etc.: follow down to the fat reference (the address of where it is stored)
        while let Ty::Ref(m, i) = t {
            if mutable && !m {
                return Err(self.at(expr_start(mc_recv), MUT_THROUGH_SHARED.to_string()));
            }
            if t.is_fat() {
                break;
            }
            if !i.is_fat() {
                fat = self.load_pointer_word(fat, 0);
            }
            t = *i;
        }
        let u8s = Ty::Ref(false, intern(Ty::Slice(intern(Ty::U8))));
        // (`s.get(1..3)` / `s.get(r)` with a range value (#304): the prelude's `__exr_str_get` of the range's bounds)
        if mc_name.as_str() == "get" && mc_args.len() == 1 && self.prog.index.contains_key("__exr_str_get") {
            let rg: Option<&Expr> = match &mc_args[0] {
                r @ Expr::Range(..) => Some(r),
                a => self.range_of_value(a).map(|r| &*self.keep_expr(r)),
            };
            if let Some(rg) = rg {
                let len = self.load_fat_metadata(fat, 0);
                let (lo, hi) = self.range_bounds(rg, len)?;
                // (`..=usize::MAX`: its end + 1 wraps to 0; out of bounds, None, as an empty range from 1 gives)
                let (lo, hi) = if matches!(rg, Expr::Range(_, Some(_), true)) {
                    let wrapped = self.b.ins().icmp_imm_u(IntCC::Equal, hi, 0);
                    let one = self.b.ins().iconst(types::I64, 1);
                    (self.b.ins().select(wrapped, one, lo), hi)
                } else {
                    (lo, hi)
                };
                let sr = Ty::Ref(false, intern(Ty::Str));
                return self.call_named("__exr_str_get", vec![Ty::Unit], &[(fat, sr), (lo, Ty::Usize), (hi, Ty::Usize)], SP).map(Some);
            }
        }
        Ok(Some(match crate::prelude::str_method_name(mc_name) {
            "len" => (Some(self.load_fat_metadata(fat, 0)), Ty::Usize),
            "is_empty" => {
                let l = self.load_fat_metadata(fat, 0);
                (Some(self.b.ins().icmp_imm_u(IntCC::Equal, l, 0)), Ty::Bool)
            }
            "make_ascii_uppercase" | "make_ascii_lowercase" if mc_args.is_empty() && mc_tf.is_empty() => {
                let name = format!("__exr_str_{mc_name}");
                return self.call_named(&name, vec![Ty::Unit], &[(fat, t)], SP).map(Some);
            }
            "as_bytes" => (Some(fat), u8s),
            // (`unsafe { s.as_bytes_mut() }`: the same bytes, to write)
            "as_bytes_mut" if mc_args.is_empty() && mc_tf.is_empty() => {
                self.check_unsafe_op("as_bytes_mut", expr_start(mc))?;
                (Some(fat), Ty::Ref(true, intern(Ty::Slice(intern(Ty::U8)))))
            }
            "as_ptr" | "as_mut_ptr" if mc_args.is_empty() && mc_tf.is_empty() => (
                Some(self.load_pointer_word(fat, 0)),
                Ty::Ptr(mutable, intern(Ty::U8)),
            ),
            "starts_with" | "ends_with"
                if let [pattern] = mc_args.as_slice()
                    && self.peek(pattern).is_some_and(crate::program::is_split_chars_pattern)
                    && let Some(&id) = self.prog.index.get(&format!("__exr_str_{mc_name}_chars")) =>
            {
                let text = Ty::Ref(false, intern(Ty::Str));
                return self.call_fn(id, Some((fat, text)), &[pattern], None, None, SP).map(Some);
            }
            // split / lines / trim / starts_with / ends_with / contains / find: prelude fns
            "split" | "split_whitespace" | "lines" | "trim" | "starts_with" | "ends_with" | "contains" | "find"
                if !(mc_name.to_string() == "split" && mc_args.first().is_some_and(|a| self.peek(a) != Some(Ty::Char)))
                    && !self.fn_pattern(mc_args.first())
                    && !self.chars_pattern(mc_name, mc_args.first())
                    && self.prog.index.contains_key(match mc_name.to_string().as_str() {
                    "split" => "__exr_str_split",
                    "split_whitespace" => "__exr_str_split_ws",
                    "lines" => "__exr_str_lines",
                    "trim" => "__exr_str_trim",
                    "starts_with" => "__exr_str_starts_with",
                    "ends_with" => "__exr_str_ends_with",
                    _ => "__exr_str_find",
                }) =>
            {
                let sref = Ty::Ref(false, intern(Ty::Str));
                let name = mc_name.to_string();
                let f = match name.as_str() {
                    "split" => "__exr_str_split",
                    "split_whitespace" => "__exr_str_split_ws",
                    "lines" => "__exr_str_lines",
                    "trim" => "__exr_str_trim",
                    "starts_with" => "__exr_str_starts_with",
                    "ends_with" => "__exr_str_ends_with",
                    _ => "__exr_str_find",
                };
                let mut args = vec![(fat, sref)];
                for a in mc_args {
                    // a char pattern (`s.contains('x')`) is made UTF-8 and passed as &str
                    let char_pat = name != "split" && self.peek(a) == Some(Ty::Char);
                    let exp = if name == "split" || char_pat { Ty::Char } else { sref };
                    let (v, t) = self.expr(a, Some(exp))?;
                    if name == "split" && t != Ty::Char {
                        return err(SP, "only `char` separators are supported in `split`");
                    }
                    // (a `&&str` / `&String` pattern becomes &str)
                    let (v, t) = match t {
                        Ty::Ref(_, Ty::Ref(_, Ty::Str)) => (v, sref),
                        Ty::Ref(_, Ty::Struct(sid)) if exp == sref => match v.and_then(|x| self.deref_to_slice(x, *sid, false)) {
                            Some((fat, ft)) => (Some(fat), ft),
                            None => (v, t),
                        },
                        _ => (v, t),
                    };
                    self.same(SP, t, exp)?;
                    if char_pat {
                        let ss = self.b.create_stack_slot(4, 1 << 0);
                        let buf = self.b.ins().stack_addr(PTR, ss, 0);
                        let bt = Ty::Ptr(true, intern(Ty::U8));
                        let (n, _) = self.call_named(
                            "__exr_char_utf8",
                            vec![Ty::Unit],
                            &[(v.unwrap(), Ty::Char), (buf, bt)],
                            SP,
                        )?;
                        let fat = self.make_fat_v(buf, n.unwrap());
                        args.push((fat, sref));
                        continue;
                    }
                    args.push((v.unwrap(), t));
                }
                let r = self.call_named(f, vec![Ty::Unit], &args, SP)?;
                // contains is whether the result of find is Some
                if name == "contains" {
                    let (v, t) = r;
                    let v = v.unwrap();
                    let tag = self.b.ins().load(types::I8, mf(), v, 0);
                    let _ = t;
                    let some = self.b.ins().icmp_imm_u(IntCC::NotEqual, tag, 0);
                    return Ok(Some((Some(some), Ty::Bool)));
                }
                return Ok(Some(r));
            }
            // `s.get(a..b)` / `s.get(a..)` / `s.get(..=b)` (syn's lit.rs): the prelude's `__exr_str_get_sub(s, a, b)`, None
            // past the end or off a char boundary (b `usize::MAX` for an open end)
            "get" if mc_args.len() == 1 && matches!(strip_paren(&mc_args[0]), Expr::Range(..)) && self.prog.index.contains_key("__exr_str_get_sub") => {
                let Expr::Range(a, b, inclusive) = strip_paren(&mc_args[0]) else { unreachable!() };
                let mut bound = |x: &Option<Box<Expr>>, open: i64| -> R<Option<Value>> {
                    match x {
                        Some(x) => Ok(self.expr(x, Some(Ty::Usize))?.0),
                        None => Ok(Some(self.b.ins().iconst(PTR, open))),
                    }
                };
                let Some(av) = bound(a, 0)? else { return Ok(Some((None, Ty::Never))) };
                let Some(mut bv) = bound(b, -1)? else { return Ok(Some((None, Ty::Never))) };
                if *inclusive && b.is_some() {
                    bv = self.b.ins().iadd_imm(bv, 1);
                }
                let sref = Ty::Ref(false, intern(Ty::Str));
                return self.call_named("__exr_str_get_sub", vec![Ty::Unit], &[(fat, sref), (av, Ty::Usize), (bv, Ty::Usize)], SP).map(Some);
            }
            // `s.chars()` / `s.bytes()`
            "chars" => {
                return self
                    .call_named("__exr_str_chars", vec![Ty::Unit], &[(fat, Ty::Ref(false, intern(Ty::Str)))], SP)
                    .map(Some);
            }
            // `"..".to_string()` / `to_owned()` are the prelude's String::from
            "to_string" | "to_owned" => {
                if self.user_code && !self.dead_stmt && (self.const_fn || self.const_initializer)
                    && let Expr::MethodCall(_, name, _, _, span) = mc
                {
                    let context = if self.const_initializer { "constants" } else { "constant functions" };
                    let tr = if name == "to_string" { "ToString" } else { "ToOwned" };
                    return Err(self.at(span.at, format!("cannot call non-const method `<str as {tr}>::{name}` in {context} (E0015)")));
                }
                return self.string_from_str(fat, SP).map(Some);
            }
            m => {
                // the prelude's `__exr_str_<m>` (`s.split("ab")` is __exr_str_split_str)
                // (if the pattern is a closure, `__exr_str_<m>_fn`)
                let fname = format!("{m}_fn");
                let chars_name = format!("{m}_chars");
                // (splitn's and rsplitn's pattern is their second argument)
                let pat_at = matches!(m, "splitn" | "rsplitn") as usize;
                let fn_pat = self.fn_pattern(mc_args.get(pat_at));
                let mut empty_pattern_types = None;
                if !fn_pat && (m == "split" || matches!(m, "strip_prefix" | "strip_suffix")
                    && self.prog.index.contains_key(&format!("__exr_str_{chars_name}")))
                {
                    if let Some(p) = mc_args.first() {
                        let array = match strip_paren(p) {
                            Expr::Ref(false, inner) => strip_paren(inner),
                            e => e,
                        };
                        if matches!(array, Expr::Array(xs) if xs.is_empty()) {
                            let ty = Ty::Array(intern(Ty::Char), 0);
                            let array_key = array as *const Expr as usize;
                            let pattern_key = p as *const Expr as usize;
                            let array_type = self.lets.insert(array_key, ty);
                            let pat = if matches!(strip_paren(p), Expr::Ref(false, _)) { Ty::Ref(false, intern(ty)) } else { ty };
                            let pattern_type = self.lets.insert(pattern_key, pat);
                            empty_pattern_types = Some([(pattern_key, pattern_type), (array_key, array_type)]);
                        }
                    }
                }
                let h = if m == "split" && !fn_pat {
                    if mc_args.first().and_then(|a| self.peek(a)).is_some_and(crate::program::is_split_chars_pattern) {
                        "split_chars"
                    } else {
                        "split_str"
                    }
                } else if fn_pat
                    && self.prog.index.contains_key(&format!("__exr_str_{fname}"))
                {
                    fname.as_str()
                } else if self.chars_pattern(mc_name, mc_args.get(pat_at)) {
                    chars_name.as_str()
                } else if m == "split_terminator"
                    && mc_args.first().and_then(|a| self.peek(a)).is_some_and(|t| t != Ty::Char)
                    && self.prog.index.contains_key("__exr_str_split_terminator_str")
                {
                    // (a str separator: `s.split_terminator(", ")`)
                    "split_terminator_str"
                } else {
                    m
                };
                // strip_prefix and strip_suffix return a view of the receiver
                // alone. The pattern is consumed while testing for the match.
                let pattern = self.bk_on() && matches!(m, "strip_prefix" | "strip_suffix");
                if pattern {
                    self.bk_frame();
                }
                let result = self.helper_method("__exr_str_", h, mc, (fat, Ty::Ref(false, intern(Ty::Str))));
                if pattern {
                    self.bk_frame_end_quiet();
                }
                for (key, previous) in empty_pattern_types.into_iter().flatten() {
                    if let Some(ty) = previous {
                        self.lets.insert(key, ty);
                    } else {
                        self.lets.remove(&key);
                    }
                }
                if let Some(r) = result? {
                    return Ok(Some(r));
                }
                // Path and OS string views share the representation of str, and the prelude provides their methods.
                if self.explicit_trait.is_none()
                    && let Some(id) = self.trait_candidate_where(&format!("str::{mc_name}"), "__PathExt", |id| {
                        self.prog.is_inherent_standin(id) && self.prog.sigs[id as usize].params.len() == mc_args.len() + 1
                    })
                {
                    let args: Vec<_> = mc_args.iter().collect();
                    let tf = (!mc_tf.is_empty()).then_some(mc_tf.as_slice());
                    let receiver = (fat, Ty::Ref(false, intern(Ty::Str)));
                    return self.call_fn(id, Some(receiver), &args, tf, None, SP).map(Some);
                }
                return err(SP, format!("no method `{mc_name}` on `&str`"));
            }
        }))
    }

    /// Whether a str method's pattern is a set of chars (`&[char]`, `[char; N]`, `&[char; N]`) that the prelude's
    /// `__exr_str_<m>_chars` takes (`s.find(&['a', 'b'][..])`, rayon's `chars.matches(*self)`)
    pub(crate) fn chars_pattern(&self, m: &str, a: Option<&Expr>) -> bool {
        a.and_then(|a| self.peek(a)).is_some_and(crate::program::is_split_chars_pattern)
            && self.prog.index.contains_key(&format!("__exr_str_{}_chars", crate::prelude::str_method_name(m)))
    }

    /// Whether a str method's pattern is a function of a char, for the prelude's `__exr_str_<m>_fn`: a closure, or a
    /// value of a closure's or a fn pointer's type (`s.starts_with(digit)` with a closure in a variable, a generic
    /// fn's `P: FnMut(char) -> bool` (proc-macro2's `Cursor::starts_with_fn`), `s.contains(is_x)` of a fn)
    pub(crate) fn fn_pattern(&self, a: Option<&Expr>) -> bool {
        let Some(a) = a else { return false };
        if matches!(strip_paren(a), Expr::Closure(..)) {
            return true;
        }
        // (`s.split(char::is_numeric)`: a char method that takes the char by value, as a fn)
        if let Expr::Path(None, p) = strip_paren(a) {
            if let [c, m] = &p.segs[..] {
                if c.name == "char" && CHAR_PREDS.contains(&m.name.as_str()) {
                    return true;
                }
            }
        }
        let Some(mut t) = self.peek(a) else {
            return self.fn_item(strip_paren(a)).is_some_and(|id| {
                let signature = &self.prog.sigs[id as usize];
                signature.params == [Ty::Char] && signature.ret == Ty::Bool
            });
        };
        while let Ty::Ref(_, i) = t {
            t = *i;
        }
        // (or a placeholder bounded by a function of one argument, `FN: Sync + Send + Fn(char) -> bool` (rayon's
        // Pattern for FN): zustc check of the generic body)
        if let Ty::Struct(sid) = t
            && self.prog.is_placeholder(sid)
            && self.prog.structs[sid as usize].placeholder.as_ref().is_some_and(|bs| bs.iter().any(|b| crate::ast_summary::parse_fn_bound(b).is_some_and(|(_, ps, _)| ps.len() == 1)))
        {
            return true;
        }
        self.closure_sig(t).is_some_and(|(ps, _)| ps.len() == 1)
    }

    /// Load the raw pointer after following any references used as the method receiver.
    fn ptr_receiver(&mut self, recv: &Expr, pt: Ty) -> R<Option<Value>> {
        let (value, mut ty) = self.expr(recv, Some(pt))?;
        let Some(mut value) = value else { return Ok(None) };
        while let Ty::Ref(_, inner) = ty {
            ty = *inner;
            if !ty.is_fat() {
                value = self.load_pointer_word(value, 0);
            }
        }
        Ok(Some(value))
    }

    /// Raw pointers: add / sub / offset / is_null / read / write / read_volatile / write_volatile / cast
    /// `p.hash(state)` of a raw or fn pointer p (its type pt): the prelude's `__exr_addr_hash(address, state)`, or
    /// `__exr_addr_meta_hash(address, metadata, state)` of a fat one (a slice's length, a trait object's table)
    fn addr_hash(&mut self, recv: &Expr, pt: Ty, state: &Expr) -> R<V> {
        let (v, mut vt) = self.expr(recv, None)?;
        let Some(mut v) = v else { return Ok((None, Ty::Never)) };
        // (through the references to it: a fat pointer is held by the address of its two words)
        while let Ty::Ref(_, i) = vt {
            if !i.is_agg() {
                v = self.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), v, 0);
            }
            vt = *i;
        }
        let fat = pt.is_fat();
        // (a fat pointer's two words as the target stores them)
        let address = if fat { self.load_pointer_word(v, 0) } else { v };
        self.scopes.push(vec![]);
        self.bind("__exr_haddr".to_string(), Ty::Usize, Some(address));
        let mut args = vec![path_expr("__exr_haddr")];
        if fat {
            let metadata = self.load_fat_metadata(v, 0);
            self.bind("__exr_hmeta".to_string(), Ty::Usize, Some(metadata));
            args.push(path_expr("__exr_hmeta"));
        }
        args.push(state.clone());
        let helper = if fat { "__exr_addr_meta_hash" } else { "__exr_addr_hash" };
        let call: &Expr = self.keep_expr(Expr::Call(Box::new(path_expr(helper)), args));
        let r = self.expr(call, Some(Ty::Unit));
        self.scopes.pop();
        r
    }

    pub(crate) fn ptr_method(&mut self, mc: &Expr, pt: Ty, elem: Ty) -> R<Option<V>> {
        let Expr::MethodCall(mc_recv, mc_name, mc_tf, mc_args, span) = mc else { unreachable!() };
        let mc_recv: &Expr = mc_recv;
        if matches!(mc_name.as_str(), "eq" | "ne") && self.prog.prim_method(pt, mc_name).is_none() {
            if !mc_tf.is_empty() {
                return err(span.at, format!("method takes 0 generic arguments but {} generic arguments were supplied (E0107)", mc_tf.len()));
            }
            let [right] = mc_args.as_slice() else {
                return err(span.at, format!("this method takes 1 argument but {} arguments were supplied (E0061)", mc_args.len()));
            };
            let helper = if matches!(pt, Ty::Ptr(true, _)) { "__exr_mut_ptr_ref_eq" } else { "__exr_const_ptr_ref_eq" };
            let mut left = mc_recv.clone();
            let mut receiver = self.peek(mc_recv).unwrap_or(pt);
            while let Ty::Ref(_, inner) = receiver {
                left = Expr::Unary("*".to_string(), Box::new(left), *span);
                receiver = *inner;
            }
            // Borrow the pointer's place until the right argument has been evaluated.
            let call = Expr::Call(Box::new(path_expr(helper)), vec![Expr::Ref(false, Box::new(left)), right.clone()]);
            let expression = if mc_name == "ne" { Expr::Unary("!".to_string(), Box::new(call), *span) } else { call };
            let expression = self.keep_expr(expression);
            return self.expr(expression, Some(Ty::Bool)).map(Some);
        }
        let mutable = matches!(mc_name.as_str(), "as_mut" | "as_mut_unchecked");
        let unchecked = matches!(mc_name.as_str(), "as_ref_unchecked" | "as_mut_unchecked");
        if matches!(mc_name.as_str(), "as_ref" | "as_ref_unchecked") || mutable && matches!(pt, Ty::Ptr(true, _)) {
            let lifetimes = mc_tf.iter().filter(|arg| matches!(arg, GArg::Lifetime(_))).count();
            let extra = mc_tf.len() - lifetimes;
            if extra > 0 {
                let args = if extra == 1 { "argument was" } else { "arguments were" };
                return err(span.at, format!("method takes 0 generic arguments but {extra} generic {args} supplied (E0107)"));
            }
            if lifetimes > 1 {
                return err(span.at, format!("method takes 1 lifetime argument but {lifetimes} lifetime arguments were supplied (E0107)"));
            }
            if !mc_args.is_empty() {
                return err(SP, format!("`{mc_name}` takes no arguments"));
            }
            self.check_unsafe_op(mc_name, span.at)?;
            let Some(value) = self.ptr_receiver(mc_recv, pt)? else { return Ok(Some((None, Ty::Never))) };
            let referent = Ty::Ref(mutable, intern(elem));
            if unchecked {
                return Ok(Some((Some(value), referent)));
            }
            // Only the data pointer determines nullness of a pointer to a DST.
            let address = if pt.is_fat() { self.load_pointer_word(value, 0) } else { value };
            let null = self.b.ins().icmp_imm_u(IntCC::Equal, address, 0);
            return self.option_if(value, referent, null).map(Some);
        }
        if let Some(count_ty) = crate::ast_infer::raw_ptr_byte_offset(mc_name) {
            if !mc_tf.is_empty() {
                return err(span.at, format!("method takes 0 generic arguments but {} generic arguments were supplied (E0107)", mc_tf.len()));
            }
            let [count] = mc_args.as_slice() else {
                return err(span.at, format!("this method takes 1 argument but {} arguments were supplied (E0061)", mc_args.len()));
            };
            if !mc_name.starts_with("wrapping_") {
                self.check_unsafe_op(mc_name, span.at)?;
            }
            let Some(pointer) = self.ptr_receiver(mc_recv, pt)? else { return Ok(Some((None, Ty::Never))) };
            let (address, metadata) = if pt.is_fat() {
                let data = self.load_pointer_word(pointer, 0);
                let metadata = self.load_fat_metadata(pointer, 0);
                (data, Some(metadata))
            } else {
                (pointer, None)
            };
            let (delta, ty) = self.expr(count, Some(count_ty))?;
            let Some(delta) = delta else { return Ok(Some((None, Ty::Never))) };
            self.same(span.at, ty, count_ty)?;
            let address = if mc_name.ends_with("sub") {
                self.b.ins().isub(address, delta)
            } else {
                self.b.ins().iadd(address, delta)
            };
            let result = metadata.map_or(address, |metadata| self.make_fat_v(address, metadata));
            return Ok(Some((Some(result), pt)));
        }
        // (E0133: the pointer methods that are `unsafe fn` in std; the wrapping_* ones, is_null and cast are safe)
        if matches!(mc_name.as_str(), "add" | "sub" | "offset" | "offset_from" | "offset_from_unsigned" | "read" | "read_volatile" | "read_unaligned" | "write" | "write_volatile" | "write_unaligned" | "write_bytes" | "drop_in_place" | "copy_to" | "copy_from" | "copy_to_nonoverlapping" | "copy_from_nonoverlapping") {
            if let Expr::MethodCall(_, _, _, _, msp) = mc {
                self.check_unsafe_op(mc_name, msp.at)?;
            }
        }
        let Some(p) = self.ptr_receiver(mc_recv, pt)? else { return Ok(Some((None, Ty::Never))) };
        let args: Vec<&Expr> = mc_args.iter().collect();
        let name = mc_name.to_string();
        Ok(Some(match name.as_str() {
            "min" | "max" if self.prog.prim_method(pt, &name).is_none() => {
                if !mc_tf.is_empty() {
                    return err(span.at, format!("method takes 0 generic arguments but {} generic arguments were supplied (E0107)", mc_tf.len()));
                }
                let [right] = args.as_slice() else {
                    return err(span.at, format!("this method takes 1 argument but {} arguments were supplied (E0061)", args.len()));
                };
                if self.user_code && (self.const_fn || self.const_initializer) {
                    return err(span.at, "pointers cannot be reliably compared during const eval");
                }
                // Preserve the wide receiver's value if evaluating the argument overwrites its slot.
                let left = if pt.is_fat() {
                    let snapshot = self.temp(pt);
                    self.copy(snapshot, p, pt);
                    snapshot
                } else {
                    p
                };
                let (value, ty) = self.expr(right, Some(pt))?;
                let (value, ty) = self.deref_coerce(value, ty, pt);
                self.same(span.at, ty, pt)?;
                let Some(right) = value else { return Ok(Some((None, Ty::Never))) };
                let ordered = self.raw_ptr_less(left, right, pt, true);
                let (first, second) = if name == "min" { (left, right) } else { (right, left) };
                (Some(self.b.ins().select(ordered, first, second)), pt)
            }
            "replace" if matches!(pt, Ty::Ptr(true, _)) => {
                if !mc_tf.is_empty() {
                    return err(span.at, format!("method takes 0 generic arguments but {} generic arguments were supplied (E0107)", mc_tf.len()));
                }
                let [value] = args.as_slice() else {
                    return err(span.at, format!("this method takes 1 argument but {} arguments were supplied (E0061)", args.len()));
                };
                self.check_unsafe_op("replace", span.at)?;
                if self.prog.maybe_unsized(elem) {
                    return err(span.at, format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(elem)));
                }
                let (new, ty) = self.expr(value, Some(elem))?;
                if ty == Ty::Never {
                    return Ok(Some((None, Ty::Never)));
                }
                self.same(span.at, ty, elem)?;
                let place = Place::Mem(p, 0, elem);
                let old = if elem.is_agg() {
                    let old = self.temp(elem);
                    self.copy(old, p, elem);
                    Some(old)
                } else {
                    self.read(place).0
                };
                self.write(place, new);
                (old, elem)
            }
            "add" | "sub" | "offset" | "wrapping_add" | "wrapping_sub" | "wrapping_offset" => {
                let it = if name.contains("offset") {
                    Ty::Isize
                } else {
                    Ty::Usize
                };
                let (n, _) = self.expr(args[0], Some(it))?;
                let mut n = n.unwrap();
                if name.ends_with("sub") {
                    n = self.b.ins().ineg(n);
                }
                (Some(self.elem_addr(p, n, elem)), pt)
            }
            // Pointer distance in elements. The unsigned method requires the result to be non-negative.
            "offset_from" | "offset_from_unsigned" => {
                if !mc_tf.is_empty() {
                    return err(span.at, format!("method takes 0 generic arguments but {} generic arguments were supplied (E0107)", mc_tf.len()));
                }
                let [origin] = args.as_slice() else {
                    return err(span.at, format!("this method takes 1 argument but {} arguments were supplied (E0061)", args.len()));
                };
                if self.prog.maybe_unsized(elem) {
                    return err(span.at, format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(elem)));
                }
                let (q, qt) = self.expr(origin, Some(Ty::Ptr(false, intern(elem))))?;
                // (`*const T` for both receivers: a `*mut T` of the same pointee too)
                if !matches!(qt, Ty::Ptr(_, i) if *i == elem) {
                    self.same(SP, qt, pt)?;
                }
                let Some(q) = q else { return Ok(Some((None, Ty::Never))) };
                let d = self.b.ins().isub(p, q);
                let (size, _) = self.prog.size_align(elem);
                let unsigned = name == "offset_from_unsigned";
                if size == 0 {
                    let never = self.b.ins().iconst(types::I8, 0);
                    self.panic_unless_at(never, 12, span.at, Some(format!("{name} requires a non-zero-sized pointee")));
                }
                let d = if size > 1 {
                    let sz = self.b.ins().iconst(PTR, size as i64);
                    if unsigned { self.b.ins().udiv(d, sz) } else { self.b.ins().sdiv(d, sz) }
                } else {
                    d
                };
                (Some(d), if unsigned { Ty::Usize } else { Ty::Isize })
            }
            "is_null" => (Some(self.b.ins().icmp_imm_u(IntCC::Equal, p, 0)), Ty::Bool),
            "read" | "read_volatile" | "read_unaligned" => {
                if elem.is_agg() {
                    // copy so that the value does not change even if the pointee is rewritten later
                    let a = self.temp(elem);
                    self.copy(a, p, elem);
                    (Some(a), elem)
                } else {
                    self.read(Place::Mem(p, 0, elem))
                }
            }
            "write" | "write_volatile" | "write_unaligned" => {
                let (v, vt) = self.expr(args[0], Some(elem))?;
                self.same(SP, vt, elem)?;
                self.write(Place::Mem(p, 0, elem), v);
                (None, Ty::Unit)
            }
            "cast" => {
                let to = match mc_tf.is_empty() {
                    false => match mc_tf.first() {
                        Some(GArg::Ty(t)) => self.parse_ty(t)?,
                        _ => return err(SP, "cast needs a type argument"),
                    },
                    // (no turbofish: the type inference gave the call, `v128_load(data.cast())`, or else the type the
                    // call is expected to have, `Box::from_raw(p.cast())` returned as a `Box<[T; N]>`)
                    true => {
                        let to = |t: Option<Ty>| match t {
                            Some(Ty::Ptr(_, t)) if !self.prog.has_param(*t) && !has_hole(self.prog, *t) => Some(*t),
                            _ => None,
                        };
                        let exp = self.cast_expected.take();
                        match to(self.peek(mc)).or_else(|| to(exp)) {
                            Some(t) => t,
                            None => return err(SP, "`cast` needs a turbofish: `p.cast::<T>()`"),
                        }
                    }
                };
                if self.prog.maybe_unsized(to) {
                    return err(span.at, format!("the size for values of type `{}` cannot be known at compilation time (E0277)", self.prog.tn(to)));
                }
                let Ty::Ptr(m, _) = pt else { unreachable!() };
                let address = if pt.is_fat() { self.load_pointer_word(p, 0) } else { p };
                (Some(address), Ty::Ptr(m, intern(to)))
            }
            // (`p.cast_mut()` / `p.cast_const()`: the same pointer, of the other mutability)
            "cast_mut" | "cast_const" => (Some(p), Ty::Ptr(name == "cast_mut", intern(elem))),
            // (`p.write_bytes(val, count)`: `count * size_of::<T>()` bytes set to val, as `ptr::write_bytes`)
            "write_bytes" if args.len() == 2 => {
                let (v, _) = self.expr(args[0], Some(Ty::U8))?;
                let (n, _) = self.expr(args[1], Some(Ty::Usize))?;
                let (size, _) = self.prog.size_align(elem);
                let c = self.b.ins().uextend(types::I32, v.unwrap());
                let sz = self.b.ins().iconst(PTR, size as i64);
                let bytes = self.b.ins().imul(n.unwrap(), sz);
                self.libc_call("memset", &[p, c, bytes]);
                (None, Ty::Unit)
            }
            // (`p.align_offset(a)`, a a power of two: the elements to step until the address is a multiple of a, or
            //  usize::MAX when no whole number of them gets there. hashbrown's `debug_assert_eq!(ptr.align_offset(
            //  align_of::<Self>()), 0)`)
            "align_offset" if args.len() == 1 => {
                let (size, _) = self.prog.size_align(elem);
                if size > 1 && !size.is_power_of_two() {
                    return err(SP, format!("unsupported `align_offset` of a pointer to `{}` (its size is no power of two)", self.prog.tn(elem)));
                }
                let (a, _) = self.expr(args[0], Some(Ty::Usize))?;
                let a = a.unwrap();
                let mask = self.b.ins().iadd_imm(a, -1);
                // (std's `assert!(align.is_power_of_two(), ..)`: 0 or any other non-power of two panics)
                let pos = if let Expr::MethodCall(.., msp) = mc { msp.at } else { SP };
                let low = self.b.ins().band(a, mask);
                let pow = self.b.ins().icmp_imm(IntCC::Equal, low, 0);
                let nz = self.b.ins().icmp_imm(IntCC::NotEqual, a, 0);
                let ok = self.b.ins().band(pow, nz);
                self.panic_unless_at(ok, 12, pos, Some("align_offset: align is not a power-of-two".into()));
                let neg = self.b.ins().ineg(p);
                let off = self.b.ins().band(neg, mask);
                let v = if size == 1 {
                    off
                } else {
                    let max = self.b.ins().iconst(PTR, -1);
                    let (rest, q) = if size == 0 {
                        (off, self.b.ins().iconst(PTR, 0))
                    } else {
                        let sm = self.b.ins().iconst(PTR, size as i64 - 1);
                        let sh = self.b.ins().iconst(PTR, size.trailing_zeros() as i64);
                        (self.b.ins().band(off, sm), self.b.ins().ushr(off, sh))
                    };
                    let whole = self.b.ins().icmp_imm(IntCC::Equal, rest, 0);
                    self.b.ins().select(whole, q, max)
                };
                (Some(v), Ty::Usize)
            }
            // (`p.len()` / `p.is_empty()` of a `*const [T]` / `*mut [T]`: the length its fat pointer carries, as std's
            // since 1.79 (zerocopy's `pointer_to_metadata`))
            "len" | "is_empty" if args.is_empty() && matches!(elem, Ty::Slice(_)) && pt.is_fat() => {
                let n = self.load_fat_metadata(p, 0);
                if name == "len" {
                    (Some(n), Ty::Usize)
                } else {
                    (Some(self.b.ins().icmp_imm(IntCC::Equal, n, 0)), Ty::Bool)
                }
            }
            // (`p.addr()`: the address as a usize; `p.is_aligned()`: whether it is a multiple of the pointee's alignment)
            "addr" if args.is_empty() => {
                let address = if pt.is_fat() { self.load_pointer_word(p, 0) } else { p };
                (Some(address), Ty::Usize)
            }
            "with_addr" | "map_addr" => {
                if !mc_tf.is_empty() {
                    return err(span.at, format!("method takes 0 generic arguments but {} generic arguments were supplied (E0107)", mc_tf.len()));
                }
                let [arg] = args.as_slice() else {
                    return err(span.at, format!("this method takes 1 argument but {} arguments were supplied (E0061)", args.len()));
                };
                // A wide pointer keeps its original metadata when its data address changes.
                let metadata = pt.is_fat().then(|| self.load_fat_metadata(p, 0));
                let (address, ty) = if name == "with_addr" {
                    self.expr(arg, Some(Ty::Usize))?
                } else {
                    let address = if pt.is_fat() { self.load_pointer_word(p, 0) } else { p };
                    let Some(&id) = self.prog.index.get("__exr_ptr_map_addr") else {
                        return err(span.at, "pointer address mapping helper is missing");
                    };
                    self.call_fn(id, Some((address, Ty::Usize)), &[*arg], None, Some(Ty::Usize), span.at)?
                };
                let Some(address) = address else { return Ok(Some((None, Ty::Never))) };
                self.same(span.at, ty, Ty::Usize)?;
                let result = if let Some(metadata) = metadata {
                    self.make_fat_v(address, metadata)
                } else {
                    address
                };
                (Some(result), pt)
            }
            "is_aligned" if args.is_empty() => {
                let (_, al) = self.prog.size_align(elem);
                let mask = self.b.ins().iconst(PTR, al.max(1) as i64 - 1);
                let low = self.b.ins().band(p, mask);
                (Some(self.b.ins().icmp_imm(IntCC::Equal, low, 0)), Ty::Bool)
            }
            // (`p.copy_to(dst, n)` / `p.copy_from(src, n)`: `n * size_of::<T>()` bytes, as `ptr::copy` (memmove);
            //  `_nonoverlapping`, as `ptr::copy_nonoverlapping` (memcpy). hashbrown's `self.ctrl(0).copy_to(..)`)
            "copy_to" | "copy_from" | "copy_to_nonoverlapping" | "copy_from_nonoverlapping" if args.len() == 2 => {
                let (q, qt) = self.expr(args[0], Some(pt))?;
                // (a reference coerces to the pointer the method takes: `*const T` of `copy_from`'s source,
                // `p.copy_from_nonoverlapping(&self.table, 1)` (hashbrown), and `*mut T` of `copy_to`'s destination from a
                // `&mut T`)
                let coerces = matches!(qt, Ty::Ref(m, i) if *i == elem && (m || name.starts_with("copy_from")));
                if !matches!(qt, Ty::Ptr(_, i) if *i == elem) && !coerces {
                    self.same(SP, qt, pt)?;
                }
                let (n, nt) = self.expr(args[1], Some(Ty::Usize))?;
                self.same(SP, nt, Ty::Usize)?;
                // (a diverging argument, `dst.copy_from(&src, return)`: nothing to copy)
                let (Some(q), Some(n)) = (q, n) else { return Ok(Some((None, Ty::Never))) };
                let (size, _) = self.prog.size_align(elem);
                let sz = self.b.ins().iconst(PTR, size as i64);
                let bytes = self.b.ins().imul(n, sz);
                let (dst, src) = if name.starts_with("copy_to") { (q, p) } else { (p, q) };
                let f = if name.ends_with("_nonoverlapping") { "memcpy" } else { "memmove" };
                self.libc_call(f, &[dst, src, bytes]);
                (None, Ty::Unit)
            }
            // The receiver carries the metadata if the pointee itself is unsized.
            "drop_in_place" if matches!(pt, Ty::Ptr(true, _)) => {
                if !mc_tf.is_empty() {
                    return err(span.at, format!("method takes 0 generic arguments but {} generic arguments were supplied (E0107)", mc_tf.len()));
                }
                if !args.is_empty() {
                    return err(span.at, format!("this method takes 0 arguments but {} arguments were supplied (E0061)", args.len()));
                }
                self.drop_in_place(p, elem);
                (None, Ty::Unit)
            }
            // (`impl Tr for *const T`: the method of `__ptr`; method_call passes the pointer)
            m if self.prog.prim_method(pt, m).is_some() => return Ok(None),
            m => {
                return err(
                    SP,
                    format!("unsupported raw pointer method `{m}`"),
                );
            }
        }))
    }

    /// Built-in integer methods (wrapping_* / checked_* / saturating_* / min / max / abs / pow /
    /// count_ones / leading_zeros / trailing_zeros / is_power_of_two / rotate_* / swap_bytes / signum)
    /// a.div_euclid(b) / a.rem_euclid(b) (rem), b a divisor the division does not trap on
    /// (128-bit ones by the prelude's division, as `/` does: the wasm32 backend has no 128-bit division op)
    fn euclid(&mut self, a: Value, b: Value, signed: bool, rem: bool, ct: Type) -> R<Value> {
        let wide = ct == types::I128;
        let t128 = if signed { Ty::I128 } else { Ty::U128 };
        if !signed {
            if wide {
                return self.div128(a, b, t128, rem, SP);
            }
            return Ok(if rem { self.b.ins().urem(a, b) } else { self.b.ins().udiv(a, b) });
        }
        // r = a % b; r + |b| if r < 0, and the quotient is q - sign(b)
        let (rr, q) = if wide {
            (self.div128(a, b, t128, true, SP)?, self.div128(a, b, t128, false, SP)?)
        } else {
            (self.b.ins().srem(a, b), self.b.ins().sdiv(a, b))
        };
        let z = self.iconst_t(ct, 0);
        let neg = self.b.ins().icmp(IntCC::SignedLessThan, rr, z);
        if rem {
            let ab = self.b.ins().iabs(b);
            let fixed = self.b.ins().iadd(rr, ab);
            return Ok(self.b.ins().select(neg, fixed, rr));
        }
        let bpos = self.b.ins().icmp(IntCC::SignedGreaterThan, b, z);
        let one = self.iconst_t(ct, 1);
        let qm = self.b.ins().isub(q, one);
        let qp = self.b.ins().iadd(q, one);
        let adj = self.b.ins().select(bpos, qm, qp);
        Ok(self.b.ins().select(neg, adj, q))
    }

    pub(crate) fn unchecked_integer_rhs(&mut self, left: Value, rhs: &Expr, ty: Ty, op: &str, pos: Sp) -> R<V> {
        let (right, right_ty) = self.expr(rhs, Some(ty))?;
        let Some(right) = right else { return Ok((None, Ty::Never)) };
        self.same(pos, right_ty, ty)?;
        let result = match op {
            "+" => self.b.ins().iadd(left, right),
            "-" => self.b.ins().isub(left, right),
            "*" => self.b.ins().imul(left, right),
            _ => unreachable!(),
        };
        Ok((Some(result), ty))
    }

    pub(crate) fn int_method(&mut self, mc: &Expr, t: Ty) -> R<Option<V>> {
        let Expr::MethodCall(mc_recv, mc_name, mc_tf, mc_args, span) = mc else { unreachable!() };
        let mc_recv: &Expr = mc_recv;
        let name = mc_name.as_str();
        if matches!(name, "make_ascii_uppercase" | "make_ascii_lowercase") {
            if !matches!(t, Ty::U8 | Ty::Char) {
                return Ok(None);
            }
            if !mc_args.is_empty() || !mc_tf.is_empty() {
                return err(SP, format!("`{name}` takes no arguments"));
            }
            let mut receiver = mc_recv.clone();
            let mut receiver_ty = self.peek(mc_recv);
            while let Some(Ty::Ref(mutable, target)) = receiver_ty {
                if !mutable {
                    return err(expr_start(mc_recv), "cannot borrow data in a shared reference as mutable (E0596)");
                }
                receiver = Expr::Unary("*".into(), Box::new(receiver), Default::default());
                receiver_ty = Some(*target);
            }
            if !is_place_expr(&receiver) {
                let (_, ty) = self.lowered(receiver, Some(t))?;
                return Ok(Some((None, if ty == Ty::Never { Ty::Never } else { Ty::Unit })));
            }
            self.bk_acc(&receiver, borrowck::Acc::Modify);
            let previous = std::mem::replace(&mut self.bk.place_mut, true);
            let place = self.place(&receiver);
            self.bk.place_mut = previous;
            let place = place?;
            let (value, ty) = self.read(place);
            self.same(SP, ty, t)?;
            let Some(value) = value else { return Ok(Some((None, Ty::Never))) };
            let start = if name == "make_ascii_uppercase" { b'a' } else { b'A' };
            let diff = self.b.ins().iadd_imm_s(value, -(start as i64));
            let ascii_letter = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, diff, 25);
            let flipped = self.b.ins().bxor_imm_u(value, 0x20);
            let value = self.b.ins().select(ascii_letter, flipped, value);
            self.write(place, Some(value));
            return Ok(Some((None, Ty::Unit)));
        }
        if !INT_BUILTINS.contains(&name) {
            return Ok(None);
        }
        if !mc_tf.is_empty() && name != "try_into" {
            return err(span.at, format!("method takes 0 generic arguments but {} supplied (E0107)", mc_tf.len()));
        }
        let args: Vec<&Expr> = mc_args.iter().collect();
        if matches!((name, t.signed()), ("cast_signed", true) | ("cast_unsigned", false)) {
            return Ok(None);
        }
        if matches!(name, "cast_signed" | "cast_unsigned") && !args.is_empty() {
            return err(SP, format!("`{name}` takes no arguments"));
        }
        // (a bool's or char's are `min` / `max` and the ASCII ones: another of the names is a trait's method the program
        // implements for it, `true.saturating_mul(3)` with `impl Sat for bool`)
        // (a char's `try_into` an integer is std's `TryFrom<char>` for u8 / u16 (and the widening ones): its code point)
        if matches!(t, Ty::Bool | Ty::Char) && !matches!(name, "min" | "max") && !name.contains("ascii") && !(t == Ty::Char && name == "try_into") {
            return Ok(None);
        }
        // (the names that exist only for signed or only for unsigned types: on the others they are no built-in
        // method, checked before the receiver is lowered, so the lookup that follows sees it unlowered)
        // (and `div_ceil` / `wrapping_add_signed` of a signed type (the one unstable in std, the other unsigned-only), of
        // a char or bool; `div_ceil` of a 128-bit one, which Cranelift cannot divide)
        let unsigned_only = matches!(name, "is_multiple_of" | "div_ceil" | "wrapping_add_signed" | "checked_add_signed" | "saturating_add_signed" | "checked_next_power_of_two" | "checked_next_multiple_of");
        // (the checked / wrapping / overflowing Euclidean division of a 128-bit one likewise: its arms below take
        // narrower types only)
        let euclid_128 = t.is_int()
            && t.bits() == 128
            && matches!(
                name,
                "wrapping_div_euclid" | "wrapping_rem_euclid" | "overflowing_div_euclid" | "overflowing_rem_euclid"
            );
        // (and the signed ones' `abs` / `signum` / `is_positive` .. of an unsigned type, an unsigned one's
        // `is_power_of_two` / `next_power_of_two` of a signed type: `5u8.abs()` is rustc's E0599)
        let signed_only = matches!(name, "saturating_abs" | "saturating_neg" | "wrapping_add_unsigned" | "wrapping_sub_unsigned" | "checked_add_unsigned" | "checked_sub_unsigned"
            | "abs" | "signum" | "is_positive" | "is_negative" | "checked_abs" | "wrapping_abs" | "overflowing_abs" | "unsigned_abs" | "checked_isqrt");
        if (signed_only && t.is_int() && !t.signed())
            || (matches!(name, "next_multiple_of" | "is_power_of_two" | "next_power_of_two") && t.signed())
            || (unsigned_only && (t.signed() || !t.is_int() || (name == "div_ceil" && t.bits() == 128)))
            || euclid_128
        {
            return Ok(None);
        }
        if matches!(name, "is_multiple_of" | "saturating_add_signed") && args.len() != 1 {
            return err(SP, format!("expected 1 argument, found {}", args.len()));
        }
        let unchecked = crate::program::unchecked_integer_operator(name);
        if unchecked.is_some() || matches!(name, "checked_add_unsigned" | "checked_sub_unsigned") {
            if !mc_tf.is_empty() {
                return err(expr_start(mc), format!("method takes 0 generic arguments but {} generic arguments were supplied (E0107)", mc_tf.len()));
            }
            if args.len() != 1 {
                return err(expr_start(mc), format!("this method takes 1 argument but {} arguments were supplied (E0061)", args.len()));
            }
        }
        if unchecked.is_some() {
            self.check_unsafe_op(name, span.at)?;
        }
        // (a `try_into`'s target left by the use around it, `usize::try_from(x)` / `x.try_into().unwrap()`, is this
        // call's: taken before the receiver is lowered, which may hold a `try_into` of its own (a call inlined there,
        // regex-automata's `usize::try_from(wire::read_u32(..))` with -O))
        let own_hint = if name == "try_into" { self.try_into_hint.take() } else { None };
        // if the receiver is `&u64` / `&mut u64`, the pointee's value (auto-deref)
        let (a, a_ty) = if matches!(self.peek(&*mc_recv), Some(Ty::Ref(..))) {
            self.expr(&*mc_recv, None)?
        } else {
            self.expr(&*mc_recv, Some(t))?
        };
        let Some(mut a) = a else {
            return Ok(Some((None, Ty::Never)));
        };
        let mut at = a_ty;
        while let Ty::Ref(_, i) = at {
            a = self.load_scalar(*i, clif_ty(*i).unwrap_or(PTR), a, 0);
            at = *i;
        }
        if let Some(op) = unchecked {
            return self.unchecked_integer_rhs(a, args[0], t, op, span.at).map(Some);
        }
        let ct = clif_ty(t).unwrap();
        let s = t.signed();
        let arg = |this: &mut Self, i: usize, want: Ty| -> R<Value> {
            let Some(e) = args.get(i) else {
                return err(SP, format!("`{name}` needs an argument"));
            };
            let (v, vt) = this.expr(e, Some(want))?;
            this.same(SP, vt, want)?;
            Ok(v.unwrap())
        };
        let ins_bool = |_this: &mut Self, c: Value| -> V { (Some(c), Ty::Bool) };
        let ascii = |this: &mut Self, lo: u8, hi: u8| -> Value {
            let x = this.b.ins().iadd_imm_s(a, -(lo as i64));
            this.b
                .ins()
                .icmp_imm_u(IntCC::UnsignedLessThanOrEqual, x, (hi - lo) as i64)
        };
        let r: V = match name {
            "cast_unsigned" => (Some(a), crate::ast_infer::unsigned_of(t)),
            "cast_signed" => (Some(a), crate::ast_infer::signed_of(t)),
            "wrapping_add" | "wrapping_sub" | "wrapping_mul" => {
                let b = arg(self, 0, t)?;
                let value = match name {
                    "wrapping_add" => self.b.ins().iadd(a, b),
                    "wrapping_sub" => self.b.ins().isub(a, b),
                    _ => self.b.ins().imul(a, b),
                };
                let value = self.scalar_to_storage(t, value);
                let storage_type = self.scalar_storage_type(t, ct);
                (Some(self.scalar_from_storage(t, ct, storage_type, value)), t)
            }
            // (unsigned: `sum.wrapping_add_signed(isize::from(d))`, unicode-width's; the bits of the signed one added)
            // (and `i.checked_add_signed(offset)`, matchit's: None below 0 or past MAX, where the sum's bits are past
            // the receiver's on the side the signed one's sign is not)
            "wrapping_add_signed" | "checked_add_signed" | "saturating_add_signed" => {
                let st = crate::ast_infer::signed_of(t);
                let b = arg(self, 0, st)?;
                let v = self.b.ins().iadd(a, b);
                if name == "wrapping_add_signed" {
                    (Some(v), t)
                } else {
                    let z = self.int_const(st, 0);
                    let neg = self.b.ins().icmp(IntCC::SignedLessThan, b, z);
                    let below = self.b.ins().icmp(IntCC::UnsignedGreaterThan, v, a);
                    let past = self.b.ins().icmp(IntCC::UnsignedLessThan, v, a);
                    let of = self.b.ins().select(neg, below, past);
                    if name == "saturating_add_signed" {
                        let max = self.int_const(t, self.prog.prim_assoc_const(t, "MAX").unwrap());
                        let limit = self.b.ins().select(neg, z, max);
                        (Some(self.b.ins().select(of, limit, v)), t)
                    } else {
                        self.option_if(v, t, of)?
                    }
                }
            }
            // (signed: the bits of the unsigned one of its width added or taken, `pos.wrapping_sub_unsigned(n)`)
            "wrapping_add_unsigned" | "wrapping_sub_unsigned" => {
                let b = arg(self, 0, crate::ast_infer::unsigned_of(t))?;
                (Some(if name == "wrapping_add_unsigned" { self.b.ins().iadd(a, b) } else { self.b.ins().isub(a, b) }), t)
            }
            "checked_add_unsigned" | "checked_sub_unsigned" => {
                let b = arg(self, 0, crate::ast_infer::unsigned_of(t))?;
                let add = name == "checked_add_unsigned";
                let edge = self.int_const(t, self.prog.prim_assoc_const(t, if add { "MAX" } else { "MIN" }).unwrap());
                // The distance from a to the signed limit fits in its unsigned counterpart.
                let (value, distance) = if add {
                    (self.b.ins().iadd(a, b), self.b.ins().isub(edge, a))
                } else {
                    (self.b.ins().isub(a, b), self.b.ins().isub(a, edge))
                };
                let overflow = self.b.ins().icmp(IntCC::UnsignedGreaterThan, b, distance);
                self.option_if(value, t, overflow)?
            }
            "wrapping_neg" => (Some(self.b.ins().ineg(a)), t),
            "wrapping_abs" => (Some(if s { self.b.ins().iabs(a) } else { a }), t),
            // (MIN saturates to MAX)
            "saturating_abs" | "saturating_neg" if s => {
                let v = if name == "saturating_abs" { self.b.ins().iabs(a) } else { self.b.ins().ineg(a) };
                let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                let max = self.int_const(t, self.prog.prim_assoc_const(t, "MAX").unwrap());
                let bad = self.b.ins().icmp(IntCC::Equal, a, min);
                (Some(self.b.ins().select(bad, max, v)), t)
            }
            // (signed: only MIN overflows; unsigned neg: everything but 0)
            "overflowing_neg" | "overflowing_abs" => {
                let v = if name == "overflowing_abs" { if s { self.b.ins().iabs(a) } else { a } } else { self.b.ins().ineg(a) };
                let of = if s {
                    let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                    self.b.ins().icmp(IntCC::Equal, a, min)
                } else if name == "overflowing_neg" {
                    self.b.ins().icmp_imm_u(IntCC::NotEqual, a, 0)
                } else {
                    self.b.ins().iconst(types::I8, 0)
                };
                self.pair_with_bool(v, t, of)?
            }
            "min" | "max" => {
                let b = arg(self, 0, t)?;
                let ins = self.b.ins();
                let v = match (name, s) {
                    ("min", true) => ins.smin(a, b),
                    ("min", false) => ins.umin(a, b),
                    ("max", true) => ins.smax(a, b),
                    _ => ins.umax(a, b),
                };
                (Some(v), t)
            }
            "abs" => {
                // (as in debug, abs of MIN panics)
                if self.overflow_checks && s {
                    let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                    let bad = self.b.ins().icmp(IntCC::Equal, a, min);
                    self.ovf_panic(bad, 6, expr_start(mc));
                }
                (Some(self.b.ins().iabs(a)), t)
            }
            // (the absolute value of MIN is representable too: view it as the unsigned type of the same width)
            "unsigned_abs" => {
                let v = if s { self.b.ins().iabs(a) } else { a };
                let ut = match t {
                    Ty::I8 => Ty::U8,
                    Ty::I16 => Ty::U16,
                    Ty::I32 => Ty::U32,
                    Ty::I64 => Ty::U64,
                    Ty::I128 => Ty::U128,
                    Ty::Isize => Ty::Usize,
                    t => t,
                };
                (Some(v), ut)
            }
            "checked_abs" | "checked_neg" => {
                let v = if name == "checked_abs" { self.b.ins().iabs(a) } else { self.b.ins().ineg(a) };
                let bad = if s {
                    let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                    self.b.ins().icmp(IntCC::Equal, a, min)
                } else if name == "checked_neg" {
                    // (for unsigned, only 0)
                    self.b.ins().icmp_imm_u(IntCC::NotEqual, a, 0)
                } else {
                    self.b.ins().iconst(types::I8, 0)
                };
                self.option_if(v, t, bad)?
            }
            "abs_diff" => {
                let b = arg(self, 0, t)?;
                let ins = self.b.ins();
                let (hi, lo) = if s {
                    (ins.smax(a, b), self.b.ins().smin(a, b))
                } else {
                    (ins.umax(a, b), self.b.ins().umin(a, b))
                };
                let ut = match t {
                    Ty::I8 => Ty::U8,
                    Ty::I16 => Ty::U16,
                    Ty::I32 => Ty::U32,
                    Ty::I64 => Ty::U64,
                    Ty::I128 => Ty::U128,
                    Ty::Isize => Ty::Usize,
                    t => t,
                };
                (Some(self.b.ins().isub(hi, lo)), ut)
            }
            "signum" => {
                let z = self.iconst_t(ct, 0);
                let gt = self.b.ins().icmp(IntCC::SignedGreaterThan, a, z);
                let lt = self.b.ins().icmp(IntCC::SignedLessThan, a, z);
                let g = self.b.ins().uextend(ct, gt);
                let l = self.b.ins().uextend(ct, lt);
                (Some(self.b.ins().isub(g, l)), t)
            }
            "is_positive" => {
                let c = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, a, 0);
                ins_bool(self, c)
            }
            "is_negative" => {
                let c = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, a, 0);
                ins_bool(self, c)
            }
            "count_ones" => {
                let v = self.b.ins().popcnt(a);
                (Some(self.convert(v, t, Ty::U32)), Ty::U32)
            }
            "count_zeros" => {
                let n = self.b.ins().bnot(a);
                let v = self.b.ins().popcnt(n);
                (Some(self.convert(v, t, Ty::U32)), Ty::U32)
            }
            "leading_zeros" => {
                let v = self.b.ins().clz(a);
                (Some(self.convert(v, t, Ty::U32)), Ty::U32)
            }
            "trailing_zeros" => {
                let v = self.b.ins().ctz(a);
                (Some(self.convert(v, t, Ty::U32)), Ty::U32)
            }
            "is_power_of_two" => {
                let c = self.b.ins().popcnt(a);
                let c = self.b.ins().icmp_imm_u(IntCC::Equal, c, 1);
                ins_bool(self, c)
            }
            "rotate_left" | "rotate_right" => {
                let b = arg(self, 0, Ty::U32)?;
                let word_type = self.scalar_storage_type(t, ct);
                let a = self.scalar_to_storage(t, a);
                let v = if name == "rotate_left" {
                    self.b.ins().rotl(a, b)
                } else {
                    self.b.ins().rotr(a, b)
                };
                (Some(self.scalar_from_storage(t, ct, word_type, v)), t)
            }
            // (x86-64 is little-endian: `to_le` is the value, `to_be` swaps its bytes)
            "to_le" => (Some(a), t),
            "swap_bytes" | "to_be" => (
                Some(if t.bits() == 8 {
                    a
                } else {
                    self.b.ins().bswap(a)
                }),
                t,
            ),
            "pow" | "wrapping_pow" | "checked_pow" | "saturating_pow" | "overflowing_pow" => {
                // exponentiation by squaring (also keeps the overflow flag: of the multiplied result and of the square still to be used)
                let checked = (name != "pow" && name != "wrapping_pow") || (name == "pow" && self.overflow_checks);
                let e0 = arg(self, 0, Ty::U32)?;
                let ofv = self.b.declare_var(types::I8);
                let f0 = self.b.ins().iconst(types::I8, 0);
                self.b.def_var(ofv, f0);
                let r = self.b.declare_var(ct);
                let bv = self.b.declare_var(ct);
                let ev = self.b.declare_var(types::I32);
                let one = self.iconst_t(ct, 1);
                self.b.def_var(r, one);
                self.b.def_var(bv, a);
                self.b.def_var(ev, e0);
                let head = self.b.create_block();
                let body = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                let e = self.b.use_var(ev);
                self.b.ins().brif(e, body, &[], done, &[]);
                self.b.switch_to_block(body);
                let e = self.b.use_var(ev);
                let bit = self.b.ins().band_imm_u(e, 1);
                let rv = self.b.use_var(r);
                let bb = self.b.use_var(bv);
                let (rm, b2, e2) = if checked {
                    let (rm, o1) = self.integer_method_overflow(2, s, rv, bb, t);
                    let (b2, o2) = self.integer_method_overflow(2, s, bb, bb, t);
                    let e2 = self.b.ins().ushr_imm_u(e, 1);
                    // (the last square is not used, so its overflow is not counted)
                    let more = self.b.ins().icmp_imm_u(IntCC::NotEqual, e2, 0);
                    let o2 = self.b.ins().band(o2, more);
                    let bitb = self.b.ins().icmp_imm_u(IntCC::NotEqual, bit, 0);
                    let o1 = self.b.ins().band(o1, bitb);
                    let o = self.b.ins().bor(o1, o2);
                    let old = self.b.use_var(ofv);
                    let o = self.b.ins().bor(old, o);
                    self.b.def_var(ofv, o);
                    (rm, b2, e2)
                } else {
                    let rm = self.b.ins().imul(rv, bb);
                    let b2 = self.b.ins().imul(bb, bb);
                    (rm, b2, self.b.ins().ushr_imm_u(e, 1))
                };
                let rn = self.b.ins().select(bit, rm, rv);
                self.b.def_var(r, rn);
                self.b.def_var(bv, b2);
                self.b.def_var(ev, e2);
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(done);
                let v = self.b.use_var(r);
                let of = self.b.use_var(ofv);
                match name {
                    "checked_pow" => self.option_if(v, t, of)?,
                    "overflowing_pow" => self.pair_with_bool(v, t, of)?,
                    "pow" if checked => {
                        self.ovf_panic(of, 2, expr_start(mc));
                        (Some(v), t)
                    }
                    "saturating_pow" => {
                        // MIN for an odd power of a negative base, MAX otherwise
                        let max = self.int_const(t, self.prog.prim_assoc_const(t, "MAX").unwrap());
                        let sat = if s {
                            let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                            let z = self.iconst_t(ct, 0);
                            let nb = self.b.ins().icmp(IntCC::SignedLessThan, a, z);
                            let odd = self.b.ins().band_imm_u(e0, 1);
                            let odd = self.b.ins().icmp_imm_u(IntCC::NotEqual, odd, 0);
                            let negr = self.b.ins().band(nb, odd);
                            self.b.ins().select(negr, min, max)
                        } else {
                            max
                        };
                        (Some(self.b.ins().select(of, sat, v)), t)
                    }
                    _ => (Some(v), t),
                }
            }
            "saturating_add" | "saturating_sub" => {
                let b = arg(self, 0, t)?;
                // (Cranelift's *_sat are for vectors, so look at the overflow and replace with the edge value)
                let add = name == "saturating_add";
                let (v, of) = match (add, s) {
                    (true, false) => self.b.ins().uadd_overflow(a, b),
                    (true, true) => self.b.ins().sadd_overflow(a, b),
                    (false, false) => self.b.ins().usub_overflow(a, b),
                    (false, true) => self.b.ins().ssub_overflow(a, b),
                };
                let max = self.int_const(t, self.prog.prim_assoc_const(t, "MAX").unwrap());
                let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                let sat = if s {
                    // overflows downward if the number added is negative, upward if the number subtracted is negative
                    let z = self.iconst_t(ct, 0);
                    let bneg = self.b.ins().icmp(IntCC::SignedLessThan, b, z);
                    if add { self.b.ins().select(bneg, min, max) } else { self.b.ins().select(bneg, max, min) }
                } else if add {
                    max
                } else {
                    min
                };
                (Some(self.b.ins().select(of, sat, v)), t)
            }
            // (MAX on an overflow, or MIN when the signs differ)
            "saturating_mul" => {
                let b = arg(self, 0, t)?;
                let (v, of) = self.integer_method_overflow(2, s, a, b, t);
                let max = self.int_const(t, self.prog.prim_assoc_const(t, "MAX").unwrap());
                let sat = if s {
                    let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                    let x = self.b.ins().bxor(a, b);
                    let z = self.iconst_t(ct, 0);
                    let neg = self.b.ins().icmp(IntCC::SignedLessThan, x, z);
                    self.b.ins().select(neg, min, max)
                } else {
                    max
                };
                (Some(self.b.ins().select(of, sat, v)), t)
            }
            "checked_add" | "checked_sub" | "checked_mul" | "checked_div" | "checked_rem" => {
                let b = arg(self, 0, t)?;
                let (v, of) = match name {
                    "checked_add" => self.integer_method_overflow(0, s, a, b, t),
                    "checked_sub" => self.integer_method_overflow(1, s, a, b, t),
                    "checked_mul" => self.integer_method_overflow(2, s, a, b, t),
                    _ => {
                        // division by 0 (and signed MIN / -1) is None. Replace with a safe divisor before dividing
                        let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
                        let bad = if s {
                            let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                            let am = self.b.ins().icmp(IntCC::Equal, a, min);
                            let bm = self.b.ins().icmp_imm_s(IntCC::Equal, b, -1);
                            let both = self.b.ins().band(am, bm);
                            self.b.ins().bor(zero, both)
                        } else {
                            zero
                        };
                        let one = self.iconst_t(ct, 1);
                        let safe = self.b.ins().select(bad, one, b);
                        if t.bits() == 128 {
                            let span = SP;
                            let q = self.div128(a, safe, t, name == "checked_rem", span)?;
                            (q, bad)
                        } else {
                        let ins = self.b.ins();
                        let q = match (name, s) {
                            ("checked_div", true) => ins.sdiv(a, safe),
                            ("checked_div", false) => ins.udiv(a, safe),
                            ("checked_rem", true) => ins.srem(a, safe),
                            _ => ins.urem(a, safe),
                        };
                        (q, bad)
                        }
                    }
                };
                self.option_if(v, t, of)?
            }
            // a tuple of (value, whether it overflowed)
            // `a.wrapping_shl(n)`: the shift amount modulo the width; checked / overflowing tell whether n >= width
            "wrapping_shl" | "wrapping_shr" | "checked_shl" | "checked_shr" | "overflowing_shl" | "overflowing_shr" => {
                let n = arg(self, 0, Ty::U32)?;
                let bits = t.bits() as i64;
                let big = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, n, bits);
                let n = self.convert(n, Ty::U32, t);
                let n = self.b.ins().band_imm_u(n, bits - 1);
                let v = if name.ends_with("shl") {
                    self.b.ins().ishl(a, n)
                } else if s {
                    self.b.ins().sshr(a, n)
                } else {
                    self.b.ins().ushr(a, n)
                };
                match &name[..3] {
                    "wra" => (Some(v), t),
                    "che" => self.option_if(v, t, big)?,
                    _ => self.pair_with_bool(v, t, big)?,
                }
            }
            // `a.unbounded_shl(n)` / `a.unbounded_shr(n)`: 0 where n >= the width (a negative signed one's shr: -1, its
            // sign through every bit), deflate64's `(!0u32).unbounded_shr(n)`
            "unbounded_shl" | "unbounded_shr" => {
                let n = arg(self, 0, Ty::U32)?;
                let bits = t.bits() as i64;
                let big = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, n, bits);
                let n = self.convert(n, Ty::U32, t);
                let n = self.b.ins().band_imm_u(n, bits - 1);
                let (v, past) = if name == "unbounded_shl" {
                    (self.b.ins().ishl(a, n), self.int_const(t, 0))
                } else if s {
                    let top = self.int_const(t, (bits - 1) as i128);
                    (self.b.ins().sshr(a, n), self.b.ins().sshr(a, top))
                } else {
                    (self.b.ins().ushr(a, n), self.int_const(t, 0))
                };
                (Some(self.b.ins().select(big, past, v)), t)
            }
            // bit order reversed: swap neighbouring bits, pairs, nibbles, then the bytes
            // (128 bits: each 64-bit half reversed, and the halves swapped)
            "reverse_bits" => {
                let rev = |this: &mut Self, mut x: Value, ct: Type, bits: u32| -> Value {
                    for (sh, m) in [(1, 0x5555_5555_5555_5555u64), (2, 0x3333_3333_3333_3333), (4, 0x0f0f_0f0f_0f0f_0f0f)] {
                        let mk = this.iconst_t(ct, m as i64);
                        let shc = this.iconst_t(ct, sh);
                        let hi = this.b.ins().ushr(x, shc);
                        let hi = this.b.ins().band(hi, mk);
                        let lo = this.b.ins().band(x, mk);
                        let lo = this.b.ins().ishl(lo, shc);
                        x = this.b.ins().bor(hi, lo);
                    }
                    if bits == 8 { x } else { this.b.ins().bswap(x) }
                };
                let x = if t.bits() == 128 {
                    let (lo, hi) = self.b.ins().isplit(a);
                    let (lo, hi) = (rev(self, lo, types::I64, 64), rev(self, hi, types::I64, 64));
                    self.b.ins().iconcat(hi, lo)
                } else {
                    rev(self, a, ct, t.bits())
                };
                (Some(x), t)
            }
            // (`MIN / -1` overflows: (MIN, true) / (0, true); a zero divisor panics as `/` does. 128 bits divide in
            // the prelude, as `/` does)
            "overflowing_div" | "overflowing_rem" | "wrapping_div" | "wrapping_rem" => {
                let b = arg(self, 0, t)?;
                let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
                let rem = name.ends_with("rem");
                self.ovf_panic(zero, if rem { 4 } else { 3 }, SP);
                let of = if s {
                    let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                    let a_min = self.b.ins().icmp(IntCC::Equal, a, min);
                    let m1 = self.iconst_t(ct, -1);
                    let b_m1 = self.b.ins().icmp(IntCC::Equal, b, m1);
                    self.b.ins().band(a_min, b_m1)
                } else {
                    self.b.ins().iconst(types::I8, 0)
                };
                let one = self.iconst_t(ct, 1);
                let sb = self.b.ins().select(of, one, b);
                let v = match (rem, s) {
                    _ if t.bits() == 128 => self.div128(a, sb, t, rem, SP)?,
                    (false, true) => self.b.ins().sdiv(a, sb),
                    (false, false) => self.b.ins().udiv(a, sb),
                    (true, true) => self.b.ins().srem(a, sb),
                    (true, false) => self.b.ins().urem(a, sb),
                };
                if name.starts_with("wrapping") {
                    (Some(v), t)
                } else {
                    self.pair_with_bool(v, t, of)?
                }
            }
            "overflowing_add" | "overflowing_sub" | "overflowing_mul" => {
                let b = arg(self, 0, t)?;
                let (v, of) = match name {
                    "overflowing_add" => self.integer_method_overflow(0, s, a, b, t),
                    "overflowing_sub" => self.integer_method_overflow(1, s, a, b, t),
                    _ => self.integer_method_overflow(2, s, a, b, t),
                };
                self.pair_with_bool(v, t, of)?
            }
            // `a.next_multiple_of(b)` (unsigned): a if a % b == 0, otherwise a + (b - a % b)
            "next_multiple_of" if !s => {
                let b = arg(self, 0, t)?;
                let r = self.b.ins().urem(a, b);
                let d = self.b.ins().isub(b, r);
                let up = self.b.ins().iadd(a, d);
                let z = self.b.ins().icmp_imm_u(IntCC::Equal, r, 0);
                (Some(self.b.ins().select(z, a, up)), t)
            }
            "is_multiple_of" => {
                let b = arg(self, 0, t)?;
                let zero_divisor = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
                let one = self.iconst_t(ct, 1);
                let divisor = self.b.ins().select(zero_divisor, one, b);
                let remainder = if t.bits() == 128 {
                    self.div128(a, divisor, t, true, SP)?
                } else {
                    self.b.ins().urem(a, divisor)
                };
                let multiple = self.b.ins().icmp_imm_u(IntCC::Equal, remainder, 0);
                let zero_value = self.b.ins().icmp_imm_u(IntCC::Equal, a, 0);
                (Some(self.b.ins().select(zero_divisor, zero_value, multiple)), Ty::Bool)
            }
            // `a.div_ceil(b)` (unsigned): a / b, one more when a % b is not 0. A b of 0 panics as `a / b` does
            "div_ceil" => {
                let b = arg(self, 0, t)?;
                if self.user_code && self.iconst_of(b).is_none_or(|c| c == 0) {
                    let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
                    self.ovf_panic(zero, 3, expr_start(mc));
                }
                let q = self.b.ins().udiv(a, b);
                let r = self.b.ins().urem(a, b);
                let nz = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
                let one = self.b.ins().uextend(ct, nz);
                (Some(self.b.ins().iadd(q, one)), t)
            }
            "rem_euclid" | "div_euclid" => {
                let b = arg(self, 0, t)?;
                (Some(self.euclid(a, b, s, name == "rem_euclid", ct)?), t)
            }
            // (None when b is 0, or for a signed MIN / -1, as checked_div; the euclidean quotient or remainder with a safe
            // divisor)
            "checked_div_euclid" | "checked_rem_euclid" => {
                let b = arg(self, 0, t)?;
                let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
                let bad = if s {
                    let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                    let am = self.b.ins().icmp(IntCC::Equal, a, min);
                    let bm = self.b.ins().icmp_imm_s(IntCC::Equal, b, -1);
                    let both = self.b.ins().band(am, bm);
                    self.b.ins().bor(zero, both)
                } else {
                    zero
                };
                let one = self.iconst_t(ct, 1);
                let safe = self.b.ins().select(bad, one, b);
                let v = self.euclid(a, safe, s, name == "checked_rem_euclid", ct)?;
                self.option_if(v, t, bad)?
            }
            // (a panic when b is 0; a signed MIN / -1 wraps: MIN, and 0 for the remainder, which a divisor of 1 gives)
            "wrapping_div_euclid" | "wrapping_rem_euclid" | "overflowing_div_euclid" | "overflowing_rem_euclid" if t.bits() < 128 => {
                let b = arg(self, 0, t)?;
                let rem = name.ends_with("rem_euclid");
                let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
                self.ovf_panic(zero, if rem { 4 } else { 3 }, SP);
                let of = if s {
                    let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                    let a_min = self.b.ins().icmp(IntCC::Equal, a, min);
                    let m1 = self.iconst_t(ct, -1);
                    let b_m1 = self.b.ins().icmp(IntCC::Equal, b, m1);
                    self.b.ins().band(a_min, b_m1)
                } else {
                    self.b.ins().iconst(types::I8, 0)
                };
                let one = self.iconst_t(ct, 1);
                let sb = self.b.ins().select(of, one, b);
                let v = self.euclid(a, sb, s, rem, ct)?;
                if name.starts_with("wrapping") {
                    (Some(v), t)
                } else {
                    self.pair_with_bool(v, t, of)?
                }
            }
            "next_power_of_two" => {
                // 1 if x <= 1, otherwise 1 << (bits - clz(x - 1))
                let one = self.iconst_t(ct, 1);
                let xm = self.b.ins().isub(a, one);
                let lz = self.b.ins().clz(xm);
                let bits = self.iconst_t(ct, t.bits() as i64);
                let sh = self.b.ins().isub(bits, lz);
                let p = self.b.ins().ishl(one, sh);
                let small = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, a, one);
                (Some(self.b.ins().select(small, one, p)), t)
            }
            // (None past the type's highest power of two, `1 << (bits - 1)`)
            "checked_next_power_of_two" => {
                let one = self.iconst_t(ct, 1);
                let xm = self.b.ins().isub(a, one);
                let lz = self.b.ins().clz(xm);
                let bits = self.iconst_t(ct, t.bits() as i64);
                let sh = self.b.ins().isub(bits, lz);
                let p = self.b.ins().ishl(one, sh);
                let small = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, a, one);
                let v = self.b.ins().select(small, one, p);
                let top_sh = self.iconst_t(ct, t.bits() as i64 - 1);
                let top = self.b.ins().ishl(one, top_sh);
                let bad = self.b.ins().icmp(IntCC::UnsignedGreaterThan, a, top);
                self.option_if(v, t, bad)?
            }
            // (`n.ilog2()` / `n.ilog10()` / `n.ilog(b)`: a base below 2 panics, then a value of 0 or below, as std's, at
            // the method's name (#[track_caller]); the checked ones are None for either. The logarithm is taken of 1 (and
            // in base 2) in their place, so it cannot loop or panic)
            "ilog2" | "ilog10" | "ilog" | "checked_ilog2" | "checked_ilog10" | "checked_ilog" => {
                let checked = name.starts_with("checked_");
                let log = name.trim_start_matches("checked_");
                let wanted = usize::from(log == "ilog");
                if args.len() != wanted {
                    return err(SP, format!("`{name}` takes {wanted} argument{}", if wanted == 1 { "" } else { "s" }));
                }
                let at = match mc {
                    Expr::MethodCall(_, _, _, _, sp) if sp.at.line != 0 => sp.at,
                    _ => expr_start(mc),
                };
                let base = if log == "ilog" { Some(arg(self, 0, t)?) } else { None };
                let bad_base = base.map(|b| if s {
                    self.b.ins().icmp_imm_s(IntCC::SignedLessThan, b, 2)
                } else {
                    self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, b, 2)
                });
                let bad = if s {
                    self.b.ins().icmp_imm_s(IntCC::SignedLessThanOrEqual, a, 0)
                } else {
                    self.b.ins().icmp_imm_u(IntCC::Equal, a, 0)
                };
                if !checked {
                    if let Some(bad_base) = bad_base {
                        self.msg_panic(bad_base, "base of integer logarithm must be at least 2", at);
                    }
                    self.msg_panic(bad, "argument of integer logarithm must be positive", at);
                }
                let one = self.int_const(t, 1);
                let safe = self.b.ins().select(bad, one, a);
                let v = match log {
                    "ilog2" => {
                        let lz = self.b.ins().clz(safe);
                        let lz = self.convert(lz, t, Ty::U32);
                        let bits = self.b.ins().iconst(types::I32, t.bits() as i64 - 1);
                        self.b.ins().isub(bits, lz)
                    }
                    "ilog10" => {
                        let wide = if t.bits() == 128 { safe } else { self.convert(safe, t, Ty::U128) };
                        let (v, _) = self.call_named("__exr_ilog10", vec![Ty::Unit], &[(wide, Ty::U128)], SP)?;
                        v.unwrap()
                    }
                    _ => {
                        let (b, bad_base) = (base.unwrap(), bad_base.unwrap());
                        let two = self.int_const(t, 2);
                        let b = self.b.ins().select(bad_base, two, b);
                        let wide = if t.bits() == 128 { safe } else { self.convert(safe, t, Ty::U128) };
                        let wide_base = if t.bits() == 128 { b } else { self.convert(b, t, Ty::U128) };
                        let (v, _) = self.call_named("__exr_ilog", vec![Ty::Unit], &[(wide, Ty::U128), (wide_base, Ty::U128)], SP)?;
                        v.unwrap()
                    }
                };
                if checked {
                    let invalid = match bad_base {
                        Some(bad_base) => self.b.ins().bor(bad, bad_base),
                        None => bad,
                    };
                    self.option_if(v, Ty::U32, invalid)?
                } else {
                    (Some(v), Ty::U32)
                }
            }
            // (`a.midpoint(b)`: `(a + b) / 2` as if in a wider type, rounded down for an unsigned type and towards zero
            // for a signed one, as std's: the floor `(a & b) + ((a ^ b) >> 1)`, one up when it is negative and the sum
            // odd)
            "midpoint" => {
                let b = arg(self, 0, t)?;
                let both = self.b.ins().band(a, b);
                let differ = self.b.ins().bxor(a, b);
                let half = if s { self.b.ins().sshr_imm_s(differ, 1) } else { self.b.ins().ushr_imm_u(differ, 1) };
                let floor = self.b.ins().iadd(both, half);
                let v = if s {
                    let odd = self.b.ins().band_imm_u(differ, 1);
                    let odd = self.b.ins().icmp_imm_u(IntCC::NotEqual, odd, 0);
                    let negative = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, floor, 0);
                    let up = self.b.ins().band(odd, negative);
                    let next = self.b.ins().iadd_imm_s(floor, 1);
                    self.b.ins().select(up, next, floor)
                } else {
                    floor
                };
                (Some(v), t)
            }
            // (`a.saturating_div(b)`: a signed MIN / -1 is MAX, the only quotient that overflows; a b of 0 panics as `a /
            // b` does)
            "saturating_div" => {
                let b = arg(self, 0, t)?;
                if self.user_code && self.iconst_of(b).is_none_or(|c| c == 0) {
                    let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
                    self.ovf_panic(zero, 3, expr_start(mc));
                }
                let one = self.iconst_t(ct, 1);
                let overflow = if s {
                    let min = self.int_const(t, self.prog.prim_assoc_const(t, "MIN").unwrap());
                    let am = self.b.ins().icmp(IntCC::Equal, a, min);
                    let bm = self.b.ins().icmp_imm_s(IntCC::Equal, b, -1);
                    Some(self.b.ins().band(am, bm))
                } else {
                    None
                };
                let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
                let unsafe_divisor = match overflow {
                    Some(overflow) => self.b.ins().bor(zero, overflow),
                    None => zero,
                };
                let safe = self.b.ins().select(unsafe_divisor, one, b);
                let q = if t.bits() == 128 {
                    self.div128(a, safe, t, false, SP)?
                } else if s {
                    self.b.ins().sdiv(a, safe)
                } else {
                    self.b.ins().udiv(a, safe)
                };
                let v = match overflow {
                    Some(overflow) => {
                        let max = self.int_const(t, self.prog.prim_assoc_const(t, "MAX").unwrap());
                        self.b.ins().select(overflow, max, q)
                    }
                    None => q,
                };
                (Some(v), t)
            }
            // (unsigned: None for a b of 0 or past MAX, else next_multiple_of's)
            "checked_next_multiple_of" => {
                let b = arg(self, 0, t)?;
                let zero = self.b.ins().icmp_imm_u(IntCC::Equal, b, 0);
                let one = self.iconst_t(ct, 1);
                let safe = self.b.ins().select(zero, one, b);
                let r = if t.bits() == 128 { self.div128(a, safe, t, true, SP)? } else { self.b.ins().urem(a, safe) };
                let d = self.b.ins().isub(safe, r);
                let (up, of) = self.integer_method_overflow(0, false, a, d, t);
                let exact = self.b.ins().icmp_imm_u(IntCC::Equal, r, 0);
                let v = self.b.ins().select(exact, a, up);
                let inexact = self.b.ins().icmp_imm_u(IntCC::NotEqual, r, 0);
                let past = self.b.ins().band(inexact, of);
                let none = self.b.ins().bor(zero, past);
                self.option_if(v, t, none)?
            }
            // (a negative value panics, as std's does; 128 bits go through the prelude's u128 version)
            "isqrt" => {
                if s {
                    let z = self.int_const(t, 0);
                    let neg = self.b.ins().icmp(IntCC::SignedLessThan, a, z);
                    // (at the method's name, as std's #[track_caller] gives it)
                    let at = match mc {
                        Expr::MethodCall(_, _, _, _, sp) if sp.at.line != 0 => sp.at,
                        _ => expr_start(mc),
                    };
                    self.msg_panic(neg, "argument of integer square root cannot be negative", at);
                }
                let v = if t.bits() == 128 {
                    let (v, _) = self.call_named("__exr_isqrt128", vec![Ty::Unit], &[(a, Ty::U128)], SP)?;
                    v.unwrap()
                } else {
                    let w = if ct == types::I64 { a } else { self.b.ins().uextend(types::I64, a) };
                    let (v, _) = self.call_named("__exr_isqrt", vec![Ty::Unit], &[(w, Ty::U64)], SP)?;
                    let v = v.unwrap();
                    if ct == types::I64 { v } else { self.b.ins().ireduce(ct, v) }
                };
                (Some(v), t)
            }
            // (signed: None below 0, else isqrt's, of 0 in its place)
            "checked_isqrt" => {
                let z = self.int_const(t, 0);
                let negative = self.b.ins().icmp(IntCC::SignedLessThan, a, z);
                let safe = self.b.ins().select(negative, z, a);
                let v = if t.bits() == 128 {
                    let (v, _) = self.call_named("__exr_isqrt128", vec![Ty::Unit], &[(safe, Ty::U128)], SP)?;
                    v.unwrap()
                } else {
                    let w = if ct == types::I64 { safe } else { self.b.ins().uextend(types::I64, safe) };
                    let (v, _) = self.call_named("__exr_isqrt", vec![Ty::Unit], &[(w, Ty::U64)], SP)?;
                    let v = v.unwrap();
                    if ct == types::I64 { v } else { self.b.ins().ireduce(ct, v) }
                };
                self.option_if(v, t, negative)?
            }
            "try_into" => {
                // the type comes from type inference's record (Result<T, TryFromIntError>)
                let hint = own_hint;
                let rt = self.lets.get(&(mc as *const Expr as usize)).copied().or_else(|| {
                    let dst = hint?;
                    self.result_of(dst, crate::program::number_try_error(t, dst)?).or_else(|| self.result_of(dst, "TryFromIntError"))
                }).or_else(|| {
                    // (our own syntax tree has no pos_key records, so use peek)
                    if self.in_fmt_args > 0 {
                        self.peek(mc)
                    } else {
                        None
                    }
                });
                let Some(Ty::Struct(rs)) = rt else {
                    return err(SP, "cannot infer the target type of `try_into`");
                };
                let Some(&dt) = self.prog.structs[rs as usize].args.first() else {
                    return err(SP, "cannot infer the target type of `try_into`");
                };
                // (`n.try_into()` of an `n: &u32`: std converts the number alone)
                if let Expr::MethodCall(recv, ..) = mc && self.user_code && let Some(given @ Ty::Ref(..)) = self.peek(recv) {
                    return err(SP, format!("the trait bound `{}: TryFrom<{}>` is not satisfied {}", self.prog.tn(dt), crate::traits::display_ty(self.prog, given), crate::traits::SOLVED_NO));
                }
                // (a code point into a char, as `char::try_from(n)`)
                if dt == Ty::Char && matches!(t, Ty::U8 | Ty::U32) && self.prog.index.contains_key("__exr_char_try_from") {
                    return self.call_named("__exr_char_try_from", vec![t], &[(a, t)], SP).map(Some);
                }
                // (`fn f(n: u32) -> Result<u64, TryFromIntError> { n.try_into() }`: a lossless one's error is Infallible)
                if self.user_code && let [_, Ty::Struct(given)] = self.prog.structs[rs as usize].args[..]
                    && let Some(name) = crate::program::number_try_error(t, dt)
                    && let Some(&error) = self.prog.struct_index.get(name).filter(|&&error| error != given && self.prog.is_prelude_struct(error))
                {
                    return err(SP, format!("type mismatch resolving `<{} as TryFrom<{}>>::Error == {}`: expected `{}` {}", self.prog.tn(dt), self.prog.tn(t),
                        self.prog.tn(Ty::Struct(given)), self.prog.tn(Ty::Struct(error)), crate::traits::SOLVED_NO.replace("E0277", "E0271")));
                }
                // (0 and 1 are a bool's; and a bool or a char is one of its own type)
                let to_bool = dt == Ty::Bool && crate::program::number_try_error(t, dt).is_some();
                if !dt.is_int() && !to_bool && dt != t {
                    return err(SP, "`try_into` is only supported between integer types");
                }
                let rs = if t == Ty::Char && dt != t {
                    let Some(error) = crate::types::char_to_int_error(dt) else {
                        return err(SP, format!("cannot convert `char` to `{}` with `try_into`", self.prog.tn(dt)));
                    };
                    let Some(Ty::Struct(rs)) = self.result_of(dt, error) else {
                        return err(SP, "cannot find the result type of `try_into`");
                    };
                    rs
                } else {
                    rs
                };
                // widen to i128 and check the range (the upper half of u128 is compared unsigned)
                let w = if ct == types::I128 {
                    a
                } else if s {
                    self.b.ins().sextend(types::I128, a)
                } else {
                    self.b.ins().uextend(types::I128, a)
                };
                let z = self.int_const(Ty::I128, 0);
                let lo_ok = if dt == t {
                    self.b.ins().iconst(types::I8, 1)
                } else if s && !dt.signed() {
                    self.b.ins().icmp(IntCC::SignedGreaterThanOrEqual, w, z)
                } else if s {
                    let lo = self.int_const(Ty::I128, self.prog.prim_assoc_const(dt, "MIN").unwrap());
                    self.b.ins().icmp(IntCC::SignedGreaterThanOrEqual, w, lo)
                } else {
                    self.b.ins().iconst(types::I8, 1)
                };
                let hi_ok = if dt == Ty::U128 || dt == t {
                    self.b.ins().iconst(types::I8, 1)
                } else {
                    let hi = self.int_const(Ty::I128, if to_bool { 1 } else { self.prog.prim_assoc_const(dt, "MAX").unwrap() });
                    if t == Ty::U128 {
                        self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, w, hi)
                    } else {
                        self.b.ins().icmp(IntCC::SignedLessThanOrEqual, w, hi)
                    }
                };
                let ok = self.b.ins().band(lo_ok, hi_ok);
                let dct = clif_ty(dt).unwrap();
                let v = if dct == types::I128 { w } else { self.b.ins().ireduce(dct, w) };
                let out = self.temp(Ty::Struct(rs));
                let vs = &self.prog.structs[rs as usize].variants;
                let okv = vs.iter().position(|v| v.name == "Ok").unwrap();
                let errv = vs.iter().position(|v| v.name == "Err").unwrap();
                let off = vs[okv].fields[0].2;
                let yes = self.b.create_block();
                let no = self.b.create_block();
                let done = self.b.create_block();
                self.b.ins().brif(ok, yes, &[], no, &[]);
                self.b.switch_to_block(yes);
                self.store_tag(out, rs, okv);
                self.b.ins().store(mf(), v, out, off as i32);
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(no);
                self.store_tag(out, rs, errv);
                // (std's TryFromIntError holds its IntErrorKind: NegOverflow below the range, else PosOverflow)
                let kind = vs[errv].fields.first().and_then(|&(_, et, eoff)| match et {
                    Ty::Struct(es) => match self.prog.structs[es as usize].fields.first() {
                        Some(&(_, Ty::Struct(ks), koff)) => {
                            let kv = &self.prog.structs[ks as usize].variants;
                            let at = |n: &str| kv.iter().position(|v| v.name == n);
                            Some((ks, eoff + koff, at("PosOverflow")?, at("NegOverflow")?))
                        }
                        _ => None,
                    },
                    _ => None,
                });
                if let Some((ks, koff, pos, neg)) = kind {
                    let at = self.b.ins().iadd_imm(out, koff as i64);
                    let above = self.b.create_block();
                    let below = self.b.create_block();
                    self.b.ins().brif(lo_ok, above, &[], below, &[]);
                    self.b.switch_to_block(above);
                    self.store_tag(at, ks, pos);
                    self.b.ins().jump(done, &[]);
                    self.b.switch_to_block(below);
                    self.store_tag(at, ks, neg);
                }
                self.b.ins().jump(done, &[]);
                self.b.switch_to_block(done);
                (Some(out), Ty::Struct(rs))
            }
            "leading_ones" | "trailing_ones" => {
                let n = self.b.ins().bnot(a);
                let c = if name == "leading_ones" { self.b.ins().clz(n) } else { self.b.ins().ctz(n) };
                (Some(self.to_u32(c, ct)), Ty::U32)
            }
            "is_ascii_digit" => {
                let c = ascii(self, b'0', b'9');
                ins_bool(self, c)
            }
            "is_ascii_uppercase" => {
                let c = ascii(self, b'A', b'Z');
                ins_bool(self, c)
            }
            "is_ascii_lowercase" => {
                let c = ascii(self, b'a', b'z');
                ins_bool(self, c)
            }
            "is_ascii_alphabetic" => {
                let u = ascii(self, b'A', b'Z');
                let l = ascii(self, b'a', b'z');
                let c = self.b.ins().bor(u, l);
                ins_bool(self, c)
            }
            "is_ascii_alphanumeric" => {
                let u = ascii(self, b'A', b'Z');
                let l = ascii(self, b'a', b'z');
                let d = ascii(self, b'0', b'9');
                let c = self.b.ins().bor(u, l);
                let c = self.b.ins().bor(c, d);
                ins_bool(self, c)
            }
            "is_ascii_hexdigit" => {
                let d = ascii(self, b'0', b'9');
                let u = ascii(self, b'A', b'F');
                let l = ascii(self, b'a', b'f');
                let c = self.b.ins().bor(u, l);
                let c = self.b.ins().bor(c, d);
                ins_bool(self, c)
            }
            // (from ! to /, from : to @, from [ to `, from { to ~)
            "is_ascii_punctuation" => {
                let mut acc = self.b.ins().iconst(types::I8, 0);
                for (lo, hi) in [(b'!', b'/'), (b':', b'@'), (b'[', b'`'), (b'{', b'~')] {
                    let c = ascii(self, lo, hi);
                    acc = self.b.ins().bor(acc, c);
                }
                ins_bool(self, acc)
            }
            "is_ascii_graphic" => {
                let c = ascii(self, b'!', b'~');
                ins_bool(self, c)
            }
            "is_ascii_control" => {
                let lo = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, a, 0x20);
                let del = self.b.ins().icmp_imm_u(IntCC::Equal, a, 0x7f);
                let c = self.b.ins().bor(lo, del);
                ins_bool(self, c)
            }
            "is_ascii" => {
                let c = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, a, 0x80);
                ins_bool(self, c)
            }
            "to_le_bytes" | "to_be_bytes" | "to_ne_bytes" => self.scalar_to_bytes(a, t, name == "to_be_bytes"),
            "is_ascii_whitespace" => {
                let mut acc = self.b.ins().iconst(types::I8, 0);
                for ch in [b' ', b'\t', b'\n', 0x0c, b'\r'] {
                    let c = self.b.ins().icmp_imm_u(IntCC::Equal, a, ch as i64);
                    acc = self.b.ins().bor(acc, c);
                }
                ins_bool(self, acc)
            }
            // (`b.eq_ignore_ascii_case(&c)` of a u8 / char, zerotrie's reader.rs: the argument by reference)
            "eq_ignore_ascii_case" => {
                let Some(e) = args.first() else {
                    return err(SP, format!("`{name}` needs an argument"));
                };
                let (v, mut vt) = self.expr(e, None)?;
                let Some(mut b) = v else {
                    return Ok(Some((None, Ty::Never)));
                };
                while let Ty::Ref(_, i) = vt {
                    b = self.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), b, 0);
                    vt = *i;
                }
                self.same(SP, vt, t)?;
                let lower = |this: &mut Self, x: Value| -> Value {
                    let d = this.b.ins().iadd_imm_s(x, -(b'A' as i64));
                    let c = this.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, d, 25);
                    let f = this.b.ins().bxor_imm_u(x, 0x20);
                    this.b.ins().select(c, f, x)
                };
                let (la, lb) = (lower(self, a), lower(self, b));
                let c = self.b.ins().icmp(IntCC::Equal, la, lb);
                ins_bool(self, c)
            }
            "to_ascii_uppercase" | "to_ascii_lowercase" => {
                let up = name == "to_ascii_uppercase";
                let c = if up {
                    ascii(self, b'a', b'z')
                } else {
                    ascii(self, b'A', b'Z')
                };
                let flipped = self.b.ins().bxor_imm_u(a, 0x20);
                (Some(self.b.ins().select(c, flipped, a)), t)
            }
            _ => unreachable!(),
        };
        Ok(Some(r))
    }
}

/// The integer methods int_method builds in (std's inherent ones: before a trait's method of the name, by path too)
pub(crate) const INT_BUILTINS: &[&str] = &[
    "cast_signed", "cast_unsigned", "wrapping_add", "wrapping_sub", "wrapping_mul", "wrapping_neg", "checked_add", "checked_sub", "checked_mul",
    "unchecked_add", "unchecked_sub", "unchecked_mul",
    "checked_div", "checked_rem", "checked_pow", "wrapping_pow", "saturating_pow", "overflowing_pow",
    "overflowing_add", "overflowing_sub", "overflowing_mul", "overflowing_div", "overflowing_rem", "wrapping_div",
    "wrapping_rem", "rem_euclid", "div_euclid", "next_multiple_of", "is_multiple_of", "div_ceil", "wrapping_add_signed", "checked_add_signed", "saturating_add_signed",
    "wrapping_add_unsigned", "wrapping_sub_unsigned", "checked_add_unsigned", "checked_sub_unsigned",
    "next_power_of_two", "checked_next_power_of_two", "isqrt", "checked_isqrt", "ilog", "ilog2", "ilog10", "checked_ilog", "checked_ilog2", "checked_ilog10",
    "midpoint", "saturating_div", "checked_next_multiple_of", "unsigned_abs", "try_into", "checked_abs", "checked_neg",
    "wrapping_abs", "saturating_abs", "saturating_neg", "overflowing_neg", "overflowing_abs", "leading_ones",
    "trailing_ones", "saturating_add", "saturating_sub", "min", "max", "abs", "pow", "count_ones", "count_zeros",
    "leading_zeros", "trailing_zeros", "is_power_of_two", "rotate_left", "rotate_right", "swap_bytes", "to_be",
    "to_le", "signum", "is_positive", "is_negative", "abs_diff", "is_ascii_digit", "is_ascii_alphabetic",
    "is_ascii_uppercase", "is_ascii_lowercase", "to_ascii_uppercase", "to_ascii_lowercase", "is_ascii_whitespace",
    "is_ascii_alphanumeric", "is_ascii_hexdigit", "is_ascii_punctuation", "is_ascii_graphic", "is_ascii_control",
    "is_ascii", "eq_ignore_ascii_case", "to_le_bytes", "to_be_bytes", "to_ne_bytes", "wrapping_shl", "wrapping_shr", "unbounded_shl", "unbounded_shr", "checked_shl",
    "checked_shr", "overflowing_shl", "overflowing_shr", "reverse_bits", "checked_div_euclid", "checked_rem_euclid",
    "saturating_mul", "wrapping_div_euclid", "wrapping_rem_euclid", "overflowing_div_euclid",
    "overflowing_rem_euclid",
];

impl Cx<'_> {
    /// A checked subslice keeps the storage loan, including when a
    /// temporary Vec is coerced to a slice before the method is lowered.
    pub(crate) fn bk_slice_view(&mut self, call: &Expr, receiver: &Expr, mutable: bool) {
        if !self.bk_on() { return; }
        let mut source = strip_paren(receiver);
        if let Expr::MethodCall(owner, method, _, args, _) = source
            && matches!(method.as_str(), "as_slice" | "as_mut_slice") && args.is_empty()
            && matches!(self.peek(owner).map(|t| self.strip_refs(t)), Some(Ty::Struct(s)) if self.std_struct_name(s) == "Vec")
        {
            source = strip_paren(owner);
        }
        self.bk_builtin_recv(call, source, mutable, true);
        if let Some(ty @ Ty::Struct(s)) = self.peek(source) && self.std_struct_name(s) == "Vec" {
            self.bk_builtin_temp_borrow(call, source, ty);
        }
    }

    pub(crate) fn bk_builtin_temp_borrow(&mut self, mc: &Expr, source: &Expr, ty: Ty) {
        if is_place_expr(source) || self.peek(source) != Some(ty) { return; }
        let key = source as *const Expr as usize;
        self.bk.direct.push(key);
        self.bk_temp_borrow(source, false, ty);
        self.bk.direct.pop();
        if let Some(&loan) = self.bk.loan_of.get(&key) {
            self.bk.loan_of.insert(mc as *const Expr as usize, loan);
        }
    }

    /// Track the implicit receiver borrow of a built-in method. Its result holds the loan when `flows` is set.
    pub(crate) fn bk_builtin_recv(&mut self, mc: &Expr, recv: &Expr, m: bool, flows: bool) {
        self.bk_builtin_recv_as(mc, recv, Ty::Ref(m, intern(Ty::Unit)), flows);
    }

    pub(crate) fn bk_builtin_recv_as(&mut self, mc: &Expr, recv: &Expr, receiver: Ty, flows: bool) {
        if !self.bk_on() {
            return;
        }
        let ev = self.bk_recv_ev(recv, receiver, flows);
        if let (true, Some(super::borrowck::Ev::Acc(_, super::borrowck::Acc::Borrow(ln), _))) = (flows, &ev) {
            self.bk.loan_of.insert(mc as *const Expr as usize, *ln);
        }
        self.bk_push(ev);
    }

    /// `v.join(sep)` of elements that are text by a `Borrow<str>` of the program's or a `Cow<str>`:
    /// `{ let __zjr = &v; let __zjs = sep; let mut __zjv: Vec<&str> = ..; for __zjx in __zjr.iter() { __zjv.push(..) } __zjv.join(__zjs) }`
    fn join_borrowed_strs(&self, recv: &Expr, sep: &Expr) -> Option<Expr> {
        let el = match self.strip_refs(self.peek(recv)?) {
            Ty::Slice(e) | Ty::Array(e, _) => *e,
            Ty::Struct(sid) => self.vec_fields(sid)?.2,
            _ => return None,
        };
        let Ty::Struct(es) = el else { return None };
        let body = if self.prog.structs[self.prog.base_of(es) as usize].name == "__CowStr" {
            "&**__zjx".to_string()
        } else {
            let prog = self.prog;
            let borrows = prog.fns_named("borrow")?.iter().any(|&c| {
                let sig = &prog.sigs[c as usize];
                // (the impl's trait is kept without its arguments: `Borrow<str>` is the one that gives a `&str`)
                sig.self_ty == Some(el)
                    && sig.ret == Ty::Ref(false, intern(Ty::Str))
                    && sig.impl_trait.as_deref().is_some_and(|it| it.split('<').next().unwrap_or(it).trim().rsplit("::").next() == Some("Borrow"))
            });
            if !borrows {
                return None;
            }
            format!("<{} as Borrow<str>>::borrow(__zjx)", prog.tn(el))
        };
        // (a loop, not iterator adapters: the prelude has only what the source names)
        let Expr::Block(_, _, rest) = crate::parse::parse_expr(&format!(
            "{{ let mut __zjv: Vec<&str> = Vec::new(); for __zjx in __zjr.iter() {{ __zjv.push({body}); }} __zjv.join(__zjs) }}"
        )).ok()? else { return None };
        let mut stmts = vec![
            Stmt::Let(Pat::Ident(false, false, "__zjr".into(), None), None, Some(Expr::Ref(false, Box::new(Expr::Paren(Box::new(recv.clone()))))), None, Default::default()),
            Stmt::Let(Pat::Ident(false, false, "__zjs".into(), None), None, Some(sep.clone()), None, Default::default()),
        ];
        stmts.extend(rest.stmts);
        Some(Expr::Block(None, false, crate::parse::Block { stmts, spos: Default::default() }))
    }

}
