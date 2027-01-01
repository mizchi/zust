use super::*;
use crate::parse::{Expr, Path, expr_pos};
use crate::types::{Ty, intern};
use lit::Lit;

// ---------------------------------------------------------------------------
// Formatting (format! / print! / println! / eprint! / eprintln! / write! / writeln!)
// ---------------------------------------------------------------------------
//
// The format string is split up at compile time, and "string pieces" and "values" are written in order to the prelude's Formatter.
// Values are written with `__exr_display::<T>` / `__exr_debug::<T>` (codegen builds their bodies per type, like drop glue).
// Writing out numbers / strings, padding, and Debug pretty-printing are Rust fns in the prelude.

/// One format spec
#[derive(Clone, Default, PartialEq)]
pub(crate) struct FmtSpec {
    width: usize,
    /// `{:w$}` / `{:1$}`: take the width from an argument (the argument's number)
    width_arg: Option<usize>,
    /// `{:.p$}` / `{:.1$}` / `{:.*}`: take the precision from an argument
    prec_arg: Option<usize>,
    fill: char,
    align: u8,
    flags: u8,
    prec: Option<usize>,
    radix: u8,
}

pub(crate) enum FmtPiece {
    Lit(String),
    Arg {
        /// The argument's number (determined from the position or the name)
        arg: usize,
        positional: bool,
        debug: bool,
        spec: FmtSpec,
    },
}

/// Splits up a format string. A named `{x}` is one of named (the named arguments), or if there is none, the variable of that name is added to the arguments
pub(crate) fn parse_fmt(
    s: &str,
    n_pos: usize,
    named: &mut Vec<String>,
    span: Sp,
) -> R<Vec<FmtPiece>> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut lit = String::new();
    let mut next = 0;
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c == '{' && cs.get(i + 1) == Some(&'{') {
            lit.push('{');
            i += 2;
            continue;
        }
        if c == '}' && cs.get(i + 1) == Some(&'}') {
            lit.push('}');
            i += 2;
            continue;
        }
        // (an error is `\u{6}index\u{6}msg`: at that char of the string, which the caller places in the literal)
        if c == '}' {
            return err(span, format!("\u{6}{i}\u{6}invalid format string: unmatched `}}` found"));
        }
        if c != '{' {
            lit.push(c);
            i += 1;
            continue;
        }
        // (`{ x}`: no white space before the argument, as rustc reads it; `{ }` and `{x }` are fine)
        let k = (i + 1..cs.len()).find(|&k| !cs[k].is_whitespace()).unwrap_or(cs.len());
        if k > i + 1 && k < cs.len() && !matches!(cs[k], '}' | ':') {
            return err(span, format!("\u{6}{k}\u{6}invalid format string: expected `}}`, found `{}`", cs[k]));
        }
        // A closing brace at the start of the format spec can be a fill character.
        let end = (i + 1..cs.len()).find(|&at| {
            cs[at] == '}' && !(cs[at - 1] == ':' && matches!(cs.get(at + 1), Some('<' | '>' | '^')))
        });
        let Some(end) = end else {
            return err(span, format!("\u{6}{}\u{6}invalid format string: expected `}}` but string was terminated", cs.len()));
        };
        let inner: String = cs[i + 1..end].iter().collect();
        i = end + 1;
        if !lit.is_empty() {
            out.push(FmtPiece::Lit(std::mem::take(&mut lit)));
        }
        let (a, sp) = match inner.split_once(':') {
            Some((a, s)) => (a.trim().to_string(), s.to_string()),
            None => (inner.trim().to_string(), String::new()),
        };
        let implicit = a.is_empty();
        let positional = implicit || a.parse::<usize>().is_ok();
        let mut arg = if a.is_empty() {
            next += 1;
            next - 1
        } else if let Ok(k) = a.parse::<usize>() {
            k
        } else {
            match named.iter().position(|n| *n == a) {
                Some(k) => n_pos + k,
                None => {
                    named.push(a);
                    n_pos + named.len() - 1
                }
            }
        };
        // [[fill]align][sign][#][0][width][.prec][type]
        let sc: Vec<char> = sp.chars().collect();
        let mut j = 0;
        let mut spec = FmtSpec {
            fill: ' ',
            ..Default::default()
        };
        let al = |c: char| match c {
            '<' => Some(1),
            '>' => Some(2),
            '^' => Some(3),
            _ => None,
        };
        if sc.len() >= 2 && al(sc[1]).is_some() {
            spec.fill = sc[0];
            spec.align = al(sc[1]).unwrap();
            j = 2;
        } else if !sc.is_empty() && al(sc[0]).is_some() {
            spec.align = al(sc[0]).unwrap();
            j = 1;
        }
        if sc.get(j) == Some(&'+') {
            spec.flags |= 2;
            j += 1;
        } else if sc.get(j) == Some(&'-') {
            spec.flags |= 8;
            j += 1;
        }
        if sc.get(j) == Some(&'#') {
            spec.flags |= 4;
            j += 1;
        }
        if sc.get(j) == Some(&'0') && sc.get(j + 1) != Some(&'$') {
            spec.flags |= 1;
            j += 1;
        }
        // Width: a number, or `name$` / `number$`
        let ws = j;
        while sc.get(j).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_') {
            j += 1;
        }
        let wtok: String = sc[ws..j].iter().collect();
        if sc.get(j) == Some(&'$') {
            j += 1;
            spec.width_arg = Some(match wtok.parse::<usize>() {
                Ok(k) => k,
                Err(_) => match named.iter().position(|n| *n == wtok) {
                    Some(k) => n_pos + k,
                    None => {
                        named.push(wtok);
                        n_pos + named.len() - 1
                    }
                },
            });
        } else {
            // Only the leading digits are the width; the rest is the type spec (`12e` / `x` / `b` etc.)
            j = ws;
            let mut w = 0;
            let mut any = false;
            while let Some(d) = sc.get(j).and_then(|c| c.to_digit(10)) {
                w = w * 10 + d as usize;
                j += 1;
                any = true;
            }
            if any {
                spec.width = w;
            }
        }
        if sc.get(j) == Some(&'.') {
            j += 1;
            let ps = j;
            while sc.get(j).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_') {
                j += 1;
            }
            let ptok: String = sc[ps..j].iter().collect();
            if sc.get(ps) == Some(&'*') {
                // `.*`: the next positional argument is the precision, and the one after it is the value
                j = ps + 1;
                spec.prec = Some(0);
                if implicit {
                    spec.prec_arg = Some(arg);
                    arg = next;
                } else {
                    spec.prec_arg = Some(next);
                }
                next += 1;
            } else if sc.get(j) == Some(&'$') {
                j += 1;
                spec.prec = Some(0);
                spec.prec_arg = Some(match ptok.parse::<usize>() {
                    Ok(k) => k,
                    Err(_) => match named.iter().position(|n| *n == ptok) {
                        Some(k) => n_pos + k,
                        None => {
                            named.push(ptok);
                            n_pos + named.len() - 1
                        }
                    },
                });
            } else {
                // Take only the digits; the rest is the type spec
                j = ps;
                let mut p = 0;
                while let Some(d) = sc.get(j).and_then(|c| c.to_digit(10)) {
                    p = p * 10 + d as usize;
                    j += 1;
                }
                spec.prec = Some(p);
            }
        }
        let ty: String = sc[j..].iter().collect();
        let (debug, radix) = match ty.as_str() {
            "" => (false, 0),
            "?" => (true, 0),
            "x" => (false, 1),
            "X" => (false, 2),
            "b" => (false, 3),
            "o" => (false, 4),
            "x?" => (true, 1),
            "X?" => (true, 2),
            "e" => (false, 5),
            "E" => (false, 6),
            "p" => (false, 7),
            t => return err(span, format!("unsupported format specifier `{t}`")),
        };
        spec.radix = radix;
        out.push(FmtPiece::Arg { arg, debug, spec, positional });
    }
    if !lit.is_empty() {
        out.push(FmtPiece::Lit(lit));
    }
    Ok(out)
}

/// An editable message occupies one aligned data record. The length is
/// data too, so changing it leaves the generated instructions and every
/// relocation unchanged. The tag keeps distinct statements from pooling.
pub fn message_data(line: u32, text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(80);
    bytes.extend_from_slice(&(text.len() as u64).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
    bytes.resize(64, 0);
    let mut h = crate::key::KeyHasher::new();
    h.add("message");
    h.add(&line);
    h.add(text);
    bytes.extend_from_slice(&h.finish().to_le_bytes());
    bytes
}

impl Cx<'_> {
    /// A &str constant (the address of the fat pointer)
    pub(crate) fn str_const(&mut self, s: &str) -> Value {
        let n = s.len();
        let p = self.data_addr(s.as_bytes().to_vec());
        self.make_fat(p, n as i64)
    }

    pub(crate) fn formatter_ty(&self) -> R<Ty> {
        let Some(&sid) = self.prog.struct_index.get("Formatter") else {
            return Err("internal: Formatter is missing from the prelude".into());
        };
        Ok(Ty::Struct(sid))
    }

    pub(crate) fn string_ty(&self) -> R<Ty> {
        let Some(&sid) = self.prog.struct_index.get("String") else {
            return Err("internal: String is missing from the prelude".into());
        };
        Ok(Ty::Struct(sid))
    }

    fn dyn_has_fmt(&self, s: &str, debug: bool) -> bool {
        let want = if debug { "Debug" } else { "Display" };
        let obj = crate::types::dyn_autos(s).0.split('<').next().unwrap_or(s).trim();
        obj.rsplit("::").next() == Some(want) || self.prog.super_args(obj, &[], want, 0).is_some() || self.dyn_impl_fmt(s, debug).is_some()
    }

    /// Calls the program's impl of Display / Debug for a trait object with dv, the address of a `&dyn ..` pair (its
    /// `self` as the impl's signature writes the object, `+ '_` and all)
    fn call_dyn_impl_fmt(&mut self, id: u32, dv: Value, f: Value) -> R<()> {
        let name = self.prog.names[id as usize].clone();
        let ps = self.prog.sigs[id as usize].params.clone();
        let (Some(&st), Some(&ft)) = (ps.first(), ps.get(1)) else { return err(SP, format!("internal: `{name}` takes self and a Formatter")) };
        self.call_named(&name, vec![], &[(dv, st), (f, ft)], SP)?;
        Ok(())
    }

    /// The program's own impl of Display / Debug for the trait object (`impl Display for dyn Expected + '_`): its fmt
    fn dyn_impl_fmt(&self, s: &str, debug: bool) -> Option<(u32, bool)> {
        let want = if debug { "Debug" } else { "Display" };
        let obj = crate::types::dyn_autos(s).0.split('<').next().unwrap_or(s).trim();
        let name = obj.rsplit("::").next().unwrap_or(obj);
        let key = format!("__dyn_{name}::<{want}>::fmt");
        let ids = self.prog.overloads.get(&key).into_iter().flatten().chain(self.prog.index.get(&key));
        for &id in ids {
            let sig = &self.prog.sigs[id as usize];
            let Some(&Ty::Ref(false, Ty::Dyn(receiver))) = sig.params.first() else { continue };
            if receiver.as_str() != s || sig.is_generic() { continue; }
            let regions = sig.regions.as_deref();
            if regions.is_some_and(|r| !r.outlives.is_empty() || !r.ty_outlives.is_empty()) { continue; }
            let need_static = regions.and_then(|r| r.self_slots.first()) == Some(&crate::types::R_STATIC);
            return Some((id, need_static));
        }
        None
    }

    /// The program's impl of Debug / Display for a Box of its own type or object (`impl Debug for Box<dyn Shape>`):
    /// its fmt, which takes the Box by reference, as the glue's x is. Selected before the Box's contents are
    fn box_fmt(&self, ty: Ty, debug: bool) -> Option<u32> {
        let Ty::Box(_) = ty else { return None };
        let tr = if debug { "Debug" } else { "Display" };
        if self.prog.prim_impls.is_empty() || !self.prog.prim_impls.contains(&(ty, tr.to_string())) {
            return None;
        }
        let keys = [format!("Box::<{tr}>::fmt"), "Box::fmt".to_string()];
        keys.iter().flat_map(|k| self.prog.overloads.get(k).into_iter().flatten().chain(self.prog.index.get(k)).copied()).find(|&id| {
            let sig = &self.prog.sigs[id as usize];
            sig.self_ty == Some(ty) && !sig.is_generic()
                && sig.impl_trait.as_deref().is_some_and(|t| t.split('<').next().unwrap_or(t).trim().rsplit("::").next() == Some(tr))
        })
    }

    // A concrete impl for &X receives &&X. Select it before
    // forwarding formatting through the reference to X.
    fn reference_fmt(&self, ty: Ty, debug: bool) -> Option<u32> {
        let Ty::Ref(_, Ty::Struct(sid)) = ty else { return None };
        if self.prog.ref_impls.is_empty() { return None; }
        let tr = if debug { "Debug" } else { "Display" };
        let name = &self.prog.structs[self.prog.base_of(*sid) as usize].name;
        let &id = self.prog.index.get(&format!("{name}::<{tr}>::fmt"))?;
        let sig = &self.prog.sigs[id as usize];
        (sig.self_ty == Some(ty) && !sig.is_generic()).then_some(id)
    }

    /// Whether it can be written as a value (whether it implements Display for `{}`, Debug for `{:?}`)
    pub(crate) fn fmt_ok(&self, t: Ty, debug: bool) -> bool {
        match t {
            t if t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str) => true,
            Ty::Never => true,
            Ty::Unit => debug,
            Ty::Ref(..) if self.reference_fmt(t, debug).is_some() => true,
            Ty::Box(_) if self.box_fmt(t, debug).is_some() => true,
            Ty::Ref(_, i) | Ty::Box(i) => self.fmt_ok(*i, debug),
            Ty::Array(e, _) | Ty::Slice(e) => debug && self.fmt_ok(*e, debug),
            Ty::Dyn(s) => self.dyn_has_fmt(s, debug) || (debug && self.prog.dyn_any_debug(s)),
            // (a raw pointer inside a value, `[*const u8; 2]` / a derived Debug's field: its address, with the helper
            // the prelude brings where the program writes a raw pointer type)
            Ty::Ptr(_, i) => debug && self.ptr_debug_helper(i.is_unsized(), matches!(*i, Ty::Dyn(_))).is_some(),
            // (a fn pointer: its address, as a raw pointer's)
            Ty::Fn(_) => debug && self.ptr_debug_helper(false, false).is_some(),
            // (core::arch's vectors: std's `__m128i(a, b)`)
            Ty::Vec(_) => debug,
            Ty::Struct(sid) => {
                let b = self.prog.base_of(sid);
                let tr = if debug { "Debug" } else { "Display" };
                if self.prog.impls.contains(&(b, tr.to_string())) {
                    return true;
                }
                // (a type parameter's placeholder (zustc check of a generic fn): its bounds give the trait, `T: Display`
                // or a trait with it among its supertraits. Its fmt glue is never run)
                if let Some(bounds) = &self.prog.structs[sid as usize].placeholder
                    && bounds.iter().any(|bound| self.prog.bound_implies(bound, &[tr], false, 0))
                {
                    return true;
                }
                debug && self.prog.is_tuple(b)
                    && self.prog.structs[sid as usize].args.iter().all(|&a| self.fmt_ok(a, true))
            }
            _ => false,
        }
    }

    /// The type parameter's placeholder in t that surely lacks the trait `{}` / `{:?}` needs, by its bounds alone
    /// (TraitDb::placeholder_lacks, in a fn whose type parameters' bounds are their whole environment, env_rigid): t
    /// itself, behind references and boxes, and for `{:?}` an array's or slice's elements and a tuple's fields. That
    /// holds of every instance, so the placeholder instance reports it, as rustc does at the generic body
    /// (`println!("{:?}", t)` of `t: T`, E0277)
    pub(crate) fn fmt_placeholder_lacking(&self, t: Ty, debug: bool, depth: u32) -> Option<Ty> {
        if depth > 8 || !self.env_rigid || !self.user_code {
            return None;
        }
        match t {
            Ty::Ref(_, i) | Ty::Box(i) => self.fmt_placeholder_lacking(*i, debug, depth + 1),
            Ty::Array(e, _) | Ty::Slice(e) if debug => self.fmt_placeholder_lacking(*e, true, depth + 1),
            Ty::Struct(sid) if self.prog.is_placeholder(sid) => {
                (!self.prog.tdb.user_assoc_placeholder(self.prog, t)
                    && self.prog.tdb.placeholder_lacks(self.prog, t, if debug { "Debug" } else { "Display" })).then_some(t)
            }
            Ty::Struct(sid) if debug && self.prog.is_tuple(sid) => {
                self.prog.structs[sid as usize].args.iter().find_map(|&a| self.fmt_placeholder_lacking(a, true, depth + 1))
            }
            _ => None,
        }
    }

    /// The error of x lacking Debug (debug_lacking's): of a type parameter's placeholder, kept by the placeholder
    /// instance's check (RIGID_FMT_BOUND)
    pub(crate) fn debug_lacking_error(&self, x: Ty) -> String {
        if self.prog.is_placeholder_ty(x) {
            return format!("`{}` doesn't implement `Debug` {}", crate::traits::display_ty(self.prog, x), super::RIGID_FMT_BOUND);
        }
        format!("`{}` doesn't implement `Debug` (E0277)", self.prog.tn(x))
    }

    /// A bound of a trait of the program's on a parameter of the program's Debug impl for t's type (through
    /// references) that t's argument surely lacks, by the trait solver, with the bound: `&Chars: Trait` of
    /// `FlatMap(&Chars)` with `impl<T: Trait> Debug for FlatMap<T>` and only `impl Trait for Chars`
    /// (traits/suggest-remove-deref-issue-140166)
    pub(crate) fn debug_impl_unmet(&self, t: Ty) -> Option<(Ty, String)> {
        let p = self.prog;
        let mut t = t;
        while let Ty::Ref(_, i) = t {
            t = *i;
        }
        let Ty::Struct(sid) = t else { return None };
        let sd = &p.structs[sid as usize];
        if sd.args.is_empty() || sd.placeholder.is_some() || p.tdb.user.is_empty() || p.tdb.user.contains("Debug") {
            return None;
        }
        let b = p.base_of(sid);
        if !p.struct_item.get(b as usize).is_some_and(|&i| i < p.prelude_from) || !p.impls.contains(&(b, "Debug".to_string()))
            || p.has_param(t) || p.names_placeholder(t, 0)
        {
            return None;
        }
        // (a std trait's method of an impl: `FlatMap::<Debug>::fmt`, or `FlatMap::fmt` where nothing else names it)
        let name = &p.structs[b as usize].name;
        let key = [format!("{name}::<Debug>::fmt"), format!("{name}::fmt")].into_iter().find(|k| p.index.contains_key(k))?;
        let debug_impl = |i: &u32| p.sigs[*i as usize].impl_trait.as_deref().is_some_and(|tr| {
            let n = tr.split('<').next().unwrap_or(tr).trim();
            n.rsplit("::").next() == Some("Debug")
        }) && self.self_fits(*i, t);
        let mut found = p.index.get(&key).into_iter().chain(p.overloads.get(&key).into_iter().flatten()).copied().filter(debug_impl);
        let id = found.next()?;
        let sg = &p.sigs[id as usize];
        let st = sg.self_ty?;
        let mut sol = vec![None; sg.generics.len().max(1)];
        if !p.match_ty(st, t, &mut sol) {
            return None;
        }
        sg.generics.iter().zip(&sol).find_map(|(g, a)| {
            let a = (*a)?;
            if p.has_param(a) || p.names_placeholder(a, 0) {
                return None;
            }
            g.1.iter().map(|bound| bound.trim()).find(|n| {
                !n.contains(['<', '(', ' ', ':', '\'', '?']) && p.tdb.user.contains(*n) && p.tdb.holds(p, a, n) == crate::traits::Ans::No
            }).map(|n| (a, n.to_string()))
        })
    }

    /// A type of the program's with no Debug that t's Debug requires: an argument of an instance whose Debug is
    /// derived (`X` of `S<X>`: the derive's impl is `impl<T: Debug> Debug for S<T>`), of a tuple, or of std's Option,
    /// Vec or Result. outer: t itself is not judged (fmt_ok has). None where none is known to lack it (a placeholder,
    /// an impl the program writes, whose bounds are its own)
    pub(crate) fn debug_lacking(&self, t: Ty, outer: bool, depth: u32) -> Option<Ty> {
        if depth > 8 {
            return None;
        }
        match t {
            // (a reference with a Debug impl of its own, `impl Debug for &X`, is not judged by X's: impls for references
            // are not in impls)
            Ty::Ref(_, i)
                if self.prog.ref_impl_pats.iter().any(|p| p.1 == "Debug")
                    || self.prog.ref_impls.iter().any(|(r, tr)| tr == "Debug" && matches!(r, Ty::Ref(_, j) if **j == *i)) =>
            {
                None
            }
            Ty::Box(_) if self.box_fmt(t, true).is_some() => None,
            Ty::Ref(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.debug_lacking(*i, outer, depth + 1),
            Ty::Struct(sid) => {
                let p = self.prog;
                let sd = &p.structs[sid as usize];
                // (a type parameter's, inside a tuple or an `Option<T>`: by its bounds alone, fmt_placeholder_lacking)
                if sd.placeholder.is_some() {
                    return self.fmt_placeholder_lacking(t, true, depth).is_some().then_some(t);
                }
                let b = p.base_of(sid);
                let user = p.struct_item.get(b as usize).is_some_and(|&i| i < p.prelude_from);
                if sd.args.is_empty() {
                    return (!outer && user && !p.is_tuple(b) && !p.impls.contains(&(b, "Debug".to_string()))).then_some(t);
                }
                // (the arguments whose Debug its Debug needs: a tuple's and a derived one's all; std's containers' their
                // elements' (`impl<T: Debug> Debug for Rc<T>`), a map's keys' and values' and a set's elements', not its
                // hasher's)
                let follows = if p.is_tuple(b) || user && p.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == "Debug")) {
                    sd.args.len()
                } else if user {
                    0
                } else {
                    match crate::prelude::unrenamed(&p.structs[b as usize].name) {
                        "Option" | "Vec" | "Result" | "Rc" | "Arc" | "RefCell" | "Mutex" | "Reverse" | "Wrapping" | "VecDeque" | "LinkedList"
                        | "BinaryHeap" | "BTreeMap" | "BTreeSet" => sd.args.len(),
                        "HashMap" => 2,
                        "HashSet" => 1,
                        _ => 0,
                    }
                };
                sd.args.iter().take(follows).find_map(|&a| self.debug_lacking(a, false, depth + 1))
            }
            _ => None,
        }
    }

    /// The prelude's helper that writes a raw pointer's `{:?}` (thin: its address; to a slice / str or a `dyn`: std's
    /// `Pointer { addr, metadata }`), if this program's prelude has it.
    pub(crate) fn ptr_debug_helper(&self, fat: bool, dyn_: bool) -> Option<&'static str> {
        let h = if dyn_ {
            "__exr_fmt_dyn_ptr"
        } else if fat {
            "__exr_fmt_fat_ptr"
        } else {
            "__exr_fmt_ptr"
        };
        (self.prog.index.contains_key(h) && self.prog.index.contains_key("__exr_fmt_ptr")).then_some(h)
    }

    /// The body of a formatting macro. If dest is Some, write! (writes to that Formatter / String)
    pub(crate) fn fmt_macro(&mut self, p: &Path, g: &crate::parse::MacroArguments, name: &str) -> R<V> {
        // Panic lowering also calls this with a synthetic path_of("format")
        // for the runtime failure branch. Only a source invocation allocates
        // a String in the user's const expression.
        if name == "format" && p.pos.line != 0 && self.user_code && !self.dead_stmt && (self.const_fn || self.const_initializer) {
            let context = if self.const_initializer { "constants" } else { "constant functions" };
            let message = format!("cannot call non-const function `format` in {context} (E0015)");
            return Err(self.at(p.pos, message));
        }
        let span = SP;
        let args = if let Some(args) = self.macro_args_of(g) {
            args
        } else {
            let Some(parsed) = crate::ast_closure::macro_args_in(g, self.mbase) else {
                return err(span, format!("`{name}!`: expected comma-separated expressions"));
            };
            // Keep the parsed expressions alive for tables keyed by their address.
            let Expr::Tuple(kept) = self.keep_expr(Expr::Tuple(parsed)) else { unreachable!() };
            kept.iter().collect()
        };
        // Formatting reads its arguments through the last placeholder, but
        // the resulting String owns the text. A break value can escape from
        // inside the macro without going through that String.
        if name == "format" && self.bk_on() && !args.iter().any(|e| super::breaks_value(e, 0)) {
            self.bk_frame();
            let r = self.fmt_macro_args(args, name);
            self.bk_frame_end_quiet();
            return r;
        }
        self.fmt_macro_args(args, name)
    }

    /// The continuation of fmt_macro (the arguments are the parsed expressions)
    pub(crate) fn fmt_macro_args(&mut self, args: Vec<&Expr>, name: &str) -> R<V> {
        let span = SP;
        let mut args = args;
        let dest = if matches!(name, "write" | "writeln") {
            if args.is_empty() {
                return err(span, format!("`{name}!` needs a destination"));
            }
            let d = args.remove(0);
            Some(self.fmt_deref_dest(d))
        } else {
            None
        };
        let newline = matches!(name, "println" | "eprintln" | "writeln");
        let fmt_s = match args.first().map(|expr| strip_paren(expr)) {
            Some(Expr::Lit(t, _)) if matches!(lit::lit(t), Some(Lit::Str(_))) => match lit::lit(t) {
                Some(Lit::Str(s)) => s,
                _ => unreachable!(),
            },
            None if newline || dest.is_some() => String::new(),
            // (`write!(f, concat!(stringify!($Rng), " {{ ... }}"))`: a format string made by concat! / stringify!)
            Some(Expr::Macro(mp, g, _)) if let Some(name) = mp.literal_macro_name() => {
                crate::acg::p5_loops_macros::lit_macro_text(name, g).or_else(|e| err(SP, e))?
            }
            // (`format_args!(a!())` with no macro `a`: that is the error, before the format string's)
            Some(Expr::Macro(mp, _, _)) if mp.segs.len() == 1 && !crate::lexer::is_std_macro(&mp.segs[0].name) => {
                return err(SP, format!("cannot find macro `{}` in this scope", mp.segs[0].name));
            }
            Some(_) => return err(SP, "format argument must be a string literal"),
            None => return err(span, format!("`{name}!` needs a format string")),
        };
        // (`{r#type}`: a raw identifier is not an argument's name, rustc says so (tests/ui fmt/raw-idents.rs))
        {
            let b = fmt_s.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'{' && b.get(i + 1) == Some(&b'{') {
                    i += 2;
                    continue;
                }
                if b[i] == b'{' && b[i + 1..].starts_with(b"r#") {
                    return err(SP, "invalid format string: raw identifiers are not supported");
                }
                i += 1;
            }
        }
        let fmt_arg = args.first().copied();
        let rest: Vec<&Expr> = args.into_iter().skip(1).collect();
        // Positional arguments and `name = expr`
        let mut pos: Vec<&Expr> = vec![];
        let mut named: Vec<String> = vec![];
        let mut named_e = vec![];
        for a in rest {
            match a {
                Expr::Assign(left, right, _) => {
                    let Expr::Path(_, p) = &**left else {
                        return err(SP, "expected `name = value`");
                    };
                    let key = ident_of(p).map(|i| i.strip_prefix("r#").unwrap_or(i)).unwrap_or_default();
                    let at = expr_pos(left);
                    if !key.is_empty() && named.iter().any(|existing| existing == key) {
                        return Err(self.at(at, format!("duplicate argument named `{key}`")));
                    }
                    named.push(key.to_owned());
                    named_e.push((&**right, at));
                }
                e => pos.push(e),
            }
        }
        let mut names = named.clone();
        // (a format string's error at its char in the literal, escapes and lines counted, as rustc points)
        let mut pieces = parse_fmt(&fmt_s, pos.len(), &mut names, span).map_err(|m| {
            match m.strip_prefix('\u{6}').and_then(|r| r.split_once('\u{6}')) {
                Some((k, msg)) => match (fmt_arg, k.parse::<usize>()) {
                    (Some(Expr::Lit(t, at)), Ok(k)) if at.line != 0 => match lit_char_pos(t, *at, k) {
                        Some(p) => self.at(p, msg.to_string()),
                        None => self.at(*at, msg.to_string()),
                    },
                    _ => msg.to_string(),
                },
                None => m,
            }
        })?;
        // Dynamic width and precision also consume formatting arguments. Only
        // the arguments written at the call site can be unused.
        let provided = pos.len() + named_e.len();
        let total = pos.len() + names.len();
        let mut used = vec![false; provided];
        let mut width_args = Vec::new();
        let mut missing = false;
        for piece in &pieces {
            if let FmtPiece::Arg { arg, spec, .. } = piece {
                if matches!(piece, FmtPiece::Arg { positional: true, .. }) && *arg >= pos.len() && *arg < provided
                    && self.user_code && !self.prog.positional_format_lints.is_empty()
                {
                    let index = *arg - pos.len();
                    let at = named_e[index].1;
                    let (line, col) = self.origin.diagnostic_pos(at);
                    if crate::program::Program::denied_at(&self.prog.positional_format_lints, (line, col.saturating_sub(1))) {
                        return Err(self.at(at, format!("named argument `{}` is not used by name", named[index])));
                    }
                }
                let counts = [spec.width_arg, spec.prec_arg].into_iter().flatten();
                for index in std::iter::once(*arg).chain(counts.clone()) {
                    if let Some(used) = used.get_mut(index) {
                        *used = true;
                    }
                    missing |= index >= total;
                }
                width_args.extend(counts);
            }
        }
        if !missing && let Some(first) = used.iter().position(|&used| !used) {
            let mut referenced_names = Vec::new();
            if first < pos.len() {
                // Start with no explicit names so the parser records only identifiers referenced by the format.
                parse_fmt(&fmt_s, pos.len(), &mut referenced_names, span)?;
            }
            let mut redundant = pos.iter().zip(&used).filter_map(|(expr, used)| {
                let (false, Expr::Path(_, path)) = (*used, *expr) else { return None };
                let ident = ident_of(path)?;
                let ident = ident.strip_prefix("r#").unwrap_or(ident);
                referenced_names.iter().any(|name| name == ident).then(|| expr_pos(expr))
            });
            if let Some(at) = redundant.next() {
                let message = if redundant.next().is_some() { "redundant arguments" } else { "redundant argument" };
                return Err(self.at(at, message.to_owned()));
            }
            let (at, message) = if first < pos.len() {
                (expr_pos(pos[first]), "argument never used")
            } else {
                (named_e[first - pos.len()].1, "named argument never used")
            };
            let message = if used[first + 1..].contains(&false) { "multiple unused formatting arguments" } else { message };
            return Err(self.at(at, message.to_owned()));
        }
        let mut slot = None;
        if !self.prog.opt && !self.inl.messages.is_empty() && matches!(name, "print" | "println" | "eprint" | "eprintln")
            && let [FmtPiece::Lit(text)] = &pieces[..] {
            let line = self.origin.diagnostic_pos(self.mbase).0;
            if self.inl.messages.get(&line) == Some(text) {
                slot = Some(line);
            }
        }
        if newline {
            pieces.push(FmtPiece::Lit("\n".into()));
        }
        // A `{x}` in the format string (a name not among the arguments) is the variable of that name. Its position is the format string's (rustc reports at `{x}`)
        let lit_pos = match fmt_arg {
            Some(Expr::Lit(_, p)) => *p,
            _ => SP,
        };
        for n in &names[named.len()..] {
            let mut pe = path_expr(&crate::parse::fmt_capture_ident(n));
            if let Expr::Path(_, p) = &mut pe {
                p.pos = lit_pos;
            }
            named_e.push((self.keep_expr(pe), lit_pos));
        }
        let all: Vec<&Expr> = pos.into_iter().chain(named_e.into_iter().map(|(expr, _)| expr)).collect();
        // The Formatter to write to
        let fty = self.formatter_ty().or_else(|e| err(span, e))?;
        let fref = Ty::Ref(true, intern(fty));
        let sty = self.string_ty().or_else(|e| err(span, e))?;
        let sref = Ty::Ref(true, intern(sty));
        let mut owned_string = None;
        let mut writer: Option<(Value, Ty, u32, bool)> = None;
        let mut dyn_writer = None;
        let f = match &dest {
            Some(d) => {
                // (`write!(x.s, ..)` is `x.s.write_fmt(..)`, which borrows x.s mutably)
                let through = !self.prog.deref_mut_of.is_empty() && self.through_deref_mut(d);
                let mut_recv = std::mem::replace(&mut self.mut_recv, if through { strip_paren(d) as *const Expr as usize } else { 0 });
                let read = self.read_no_move(d);
                self.mut_recv = mut_recv;
                let (v, t) = read?;
                let v = v.ok_or("expected a destination")?;
                if !is_place_expr(d) {
                    self.own_temp(v, t);
                }
                let mut t = t;
                let mut v = v;
                while let Ty::Ref(_, i) = t {
                    if matches!(i, Ty::Dyn(_)) {
                        break;
                    }
                    // (a `&mut [u8]`, whose io::Write impl advances the reference itself: `write!(&mut buf[..], ..)`, and a
                    // reference to one, `write!(&mut out, ..)`, whose place holds the fat pointer's pair as a struct's
                    // would its fields)
                    if matches!(t, Ty::Ref(true, Ty::Slice(Ty::U8))) && self.prog.trait_fn_for("Write", "write_fmt", t).is_some() {
                        break;
                    }
                    if matches!(i, Ty::Ref(true, Ty::Slice(Ty::U8))) && self.prog.trait_fn_for("Write", "write_fmt", *i).is_some() {
                        t = *i;
                        break;
                    }
                    // (a `&mut Box<dyn Write>`: the Box's pair, which the reference points to, is the object's)
                    if matches!(i, Ty::Box(Ty::Dyn(_))) {
                        t = *i;
                        break;
                    }
                    if matches!(i, Ty::Struct(_)) {
                        t = *i;
                        break;
                    }
                    v = self.load_pointer_word(v, 0);
                    t = *i;
                }
                if t == fty {
                    // (a program's `write!(f, "{}", x)` into a Formatter formats its arguments with their own specs, as
                    // std's `f.write_fmt(args)` does with a Formatter of its own: `{:>5}` of a type whose Display
                    // writes `write!(f, "{}", self.0)` is not padded, nor is a LowerHex impl's `{}` in hex. A write! in
                    // the prelude stands for std's `self.0.fmt(f)`, which passes f's spec on)
                    let own = !self.prog.item_of.get(self.root as usize).copied().flatten().is_some_and(|i| i >= self.prog.prelude_from);
                    if own && pieces.iter().any(|p| matches!(p, FmtPiece::Arg { .. })) && self.prog.index.contains_key("__exr_sub_formatter") {
                        self.call_named("__exr_sub_formatter", vec![Ty::Unit], &[(v, fref)], span)?.0.unwrap()
                    } else {
                        v
                    }
                } else if t == sty {
                    if self.user_code && !self.prog.fmt_write_scopes.is_empty()
                        && !self.prog.sigs[self.root as usize].generics.iter().any(|(name, bounds)| {
                            self.env.params.iter().any(|(n, ty)| n == name && (*ty == sty || matches!(*ty, Ty::Ref(_, inner) if *inner == sty)))
                                && bounds.iter().any(|b| b == "__FWr" || b.ends_with("fmt::Write") || b.ends_with("::__FWr"))
                        })
                    {
                        let (line, column) = self.origin.diagnostic_pos(self.mstart);
                        let pos = (line, column.saturating_sub(1));
                        if self.prog.fmt_write_scopes.iter().rev().find(|&&(lo, hi, _)| lo <= pos && pos <= hi)
                            .is_some_and(|scope| scope.2 == 0)
                        {
                            return err(self.mstart, "cannot write into `String`: trait `std::fmt::Write` is not in scope (E0599)");
                        }
                    }
                    self.call_named("__exr_formatter", vec![Ty::Unit], &[(v, sref)], span)?.0.unwrap()
                } else if self.prog.is_placeholder_ty(t) && self.prog.implements(t, "__FWr") {
                    // The format arguments and result are known even though a
                    // generic writer's concrete method is not selected yet.
                    let (s, _) = self.call_named("String::new", vec![], &[], span)?;
                    let s = s.unwrap();
                    self.own_temp_at(s, sty);
                    self.call_named("__exr_formatter", vec![Ty::Unit], &[(s, sref)], span)?.0.unwrap()
                } else if let Ty::Ref(_, Ty::Dyn(object)) | Ty::Box(Ty::Dyn(object)) = t
                    && let Some(trait_name) = ["__FWr", "Write"].into_iter().find(|name| self.prog.implements(Ty::Dyn(object), name))
                {
                    dyn_writer = Some((*d, v, t, object, trait_name));
                    let (s, _) = self.call_named("String::new", vec![], &[], span)?;
                    let s = s.unwrap();
                    owned_string = Some(s);
                    self.call_named("__exr_formatter", vec![Ty::Unit], &[(s, sref)], span)?.0.unwrap()
                } else if let Some((id, takes_arguments)) = match t {
                    // (the macro is the method call `w.write_fmt(..)`: also an inherent one, but where w's type is a
                    // parameter in the generic body, whose bound's it is)
                    Ty::Struct(sid) => self.prog.method(sid, "write_fmt").filter(|&id| {
                        let sig = &self.prog.sigs[id as usize];
                        sig.impl_trait.is_none() && sig.has_self
                            && !self.gen_ty(d, 0).is_some_and(|t| matches!(self.strip_refs(t), Ty::Param(_)))
                            && matches!(sig.params.as_slice(), [Ty::Ref(true, _), Ty::Struct(args)] if self.std_struct_name(*args) == "Arguments")
                    }).map(|id| (id, true))
                        .or_else(|| self.prog.std_method(sid, "write_str").map(|id| (id, false)))
                        .or_else(|| self.prog.trait_fn_for("Write", "write_fmt", t).map(|id| (id, true))),
                    Ty::Ref(true, Ty::Slice(Ty::U8)) => self.prog.trait_fn_for("Write", "write_fmt", t).map(|id| (id, true)),
                    _ => None,
                } {
                    // Format into a String, then call the destination with text or fmt::Arguments.
                    writer = Some((v, t, id, takes_arguments));
                    let (s, _) = self.call_named("String::new", vec![], &[], span)?;
                    let s = s.unwrap();
                    owned_string = Some(s);
                    self.call_named("__exr_formatter", vec![Ty::Unit], &[(s, sref)], span)?.0.unwrap()
                } else {
                    return err(
                        SP,
                        format!("cannot write into `{}`", self.prog.tn(t)),
                    );
                }
            }
            None => {
                // (the String of format! reserves the length of the fixed parts + 8 bytes per argument up front: saves the realloc on every growth)
                let (s, _) = if self.prog.index.contains_key("__exr_string_cap") {
                    let lits: usize = pieces.iter().map(|p| match p {
                        FmtPiece::Lit(l) => l.len(),
                        _ => 8,
                    }).sum();
                    let capacity = if slot.is_some() { 64 } else { lits.max(8) };
                    let n = self.b.ins().iconst(types::I64, capacity as i64);
                    self.call_named("__exr_string_cap", vec![Ty::Unit], &[(n, Ty::Usize)], span)?
                } else {
                    self.call_named("String::new", vec![], &[], span)?
                };
                let s = s.unwrap();
                owned_string = Some(s);
                self.call_named("__exr_formatter", vec![Ty::Unit], &[(s, sref)], span)?.0.unwrap()
            }
        };
        // (a fn item by value, `format!("{}", foo)`: its own type, `fn() {foo}`, has none of the fmt traits; std's
        // Pointer is of fn pointers alone)
        for pc in &pieces {
            if let FmtPiece::Arg { arg, debug, spec, .. } = pc
                && let Some(e) = all.get(*arg).map(|e| strip_paren(e))
                && matches!(e, Expr::Path(None, _))
                && let Some(item) = self.fn_item(e)
                && !matches!(self.peek(e), Some(t) if !matches!(t, Ty::Fn(_)))
            {
                let shown = self.fn_item_ty_shown(item);
                let tr = match (debug, spec.radix) {
                    (true, _) => "Debug",
                    (false, 0) => "Display",
                    (false, 1) => "LowerHex",
                    (false, 2) => "UpperHex",
                    (false, 3) => "Binary",
                    (false, 4) => "Octal",
                    (false, 5) => "LowerExp",
                    (false, 6) => "UpperExp",
                    _ => "Pointer",
                };
                let msg = match tr {
                    "Debug" | "Display" => format!("`{shown}` doesn't implement `{tr}` (E0277)"),
                    _ => format!("the trait bound `{shown}: {tr}` is not satisfied (E0277)"),
                };
                return err(SP, msg);
            }
        }
        // Each argument is evaluated once (without moving) and made into an address
        let mut vals: Vec<(Value, Ty, Sp)> = vec![];
        self.in_fmt_args += 1;
        let r = self.fmt_eval_args(&all, &width_args, &mut vals, dest);
        self.in_fmt_args -= 1;
        r?;
        if vals.len() < all.len() {
            return Ok((None, Ty::Never));
        }
        let mut cur = FmtSpec {
            fill: ' ',
            ..Default::default()
        };
        let str_ref = Ty::Ref(false, intern(Ty::Str));
        // The default io::Write::write_fmt stops at the first failed write.
        // Flush each piece before invoking the next argument's formatter.
        let stream = if let Some((wv, wt, id, true)) = writer
            && self.prog.sigs[id as usize].trait_of.as_deref() == Some("Write")
            && self.prog.index.contains_key("__exr_io_piece")
        {
            let (result, ty) = self.call_named("__exr_io_start", vec![Ty::Unit], &[], span)?;
            let values = [(wv, Ty::Ref(true, intern(wt))), (f, fref), (result.unwrap(), Ty::Ref(true, intern(ty)))];
            self.own_temp_at(owned_string.unwrap(), sty);
            Some((wt, values, (result, ty), self.b.create_block()))
        } else { None };
        for (index, pc) in pieces.iter().enumerate() {
            if index > 0 && let Some((wt, values, _, done)) = stream {
                let (ok, _) = self.call_named("__exr_io_piece", vec![wt], &values, span)?;
                let next = self.b.create_block();
                self.b.ins().brif(ok.unwrap(), next, &[], done, &[]);
                self.b.switch_to_block(next);
            }
            match pc {
                FmtPiece::Lit(s) => {
                    let l = if let Some(line) = slot.take() {
                        let index = self.datas.len();
                        let record = self.data_addr(message_data(line, s));
                        let len = self.load_pointer_word(record, 0);
                        let data = self.b.ins().iadd_imm_s(record, 8);
                        if self.datas.len() > index {
                            self.inl.emitted_messages.lock().unwrap().push((line, self.root, index));
                        }
                        self.make_fat_v(data, len)
                    } else if self.prog.opt && index == 0 && name == "format" && !self.inl.messages.is_empty()
                        // Match the written literal too. An escaped or raw string
                        // in another invocation can produce the same text.
                        && let Some(Expr::Lit(raw, _)) = fmt_arg
                        && raw.strip_prefix('"').and_then(|x| x.strip_prefix(s.as_str())).is_some_and(|x| x.starts_with('{'))
                        && let Some((&at, _)) = self.inl.messages.iter().find(|(_, text)| *text == s)
                    {
                        // Release builds keep the same constant and its static length.
                        // Only a new, independently emitted data item is eligible.
                        let index = self.datas.len();
                        let value = self.str_const(s);
                        if self.datas.len() == index + 1 {
                            self.inl.emitted_messages.lock().unwrap().push((at, self.root, index));
                        }
                        value
                    } else {
                        self.str_const(s)
                    };
                    self.call_named("__exr_fmt_lit", vec![Ty::Unit], &[(f, fref), (l, str_ref)], span)?;
                }
                FmtPiece::Arg { arg, debug, spec, .. } => {
                    let Some(&(v, t, asp)) = vals.get(*arg) else {
                        return err(span, format!("format string refers to argument {arg}, but there are {}", vals.len()));
                    };
                    // (`{:?}` of a raw pointer, or of a reference to one: the address in hex)
                    let mut pt = t;
                    while let Ty::Ref(_, i) = pt {
                        pt = *i;
                    }
                    // (a radix or exponent spec of std's NonZero types: their number's, which is their one field, as
                    // std's impls delegate to it: `{:x}` of `NonZeroU8::new(255)` is `ff`)
                    let (v, t, pt) = match self.nonzero_inner(pt) {
                        Some(it) if (1..=6).contains(&spec.radix) => {
                            let (mut pv, mut rt) = (v, t);
                            while let Ty::Ref(_, i) = rt {
                                pv = self.load_pointer_word(pv, 0);
                                rt = *i;
                            }
                            (pv, it, it)
                        }
                        _ => (v, t, pt),
                    };
                    let ptr_debug = *debug && (matches!(pt, Ty::Ptr(_, i) if !i.is_unsized()) || matches!(pt, Ty::Fn(_))) && self.prog.index.contains_key("__exr_fmt_ptr");
                    // (but a fn item's own type, `fn() {foo}`, has no Debug: only the fn pointer it coerces to has; nor
                    // has a value with one in it, `Some(foo)`, `[foo]`, `(foo, 1)`, a `let v = vec![foo];`)
                    if *debug && let Some(item) = all.get(*arg).and_then(|e| self.fn_item_within(e, 0)) && self.ty_holds_fn(pt) {
                        return err(asp, format!("`{}` doesn't implement `Debug` (E0277)", self.fn_item_ty_shown(item)));
                    }
                    // (`{:x}` / `{:X}` / `{:b}` / `{:o}` / `{:e}` / `{:E}` of a value that is no number (a float's only in
                    // `{:e}` / `{:E}`): its fmt trait's impl, the prelude's LowerHex and so on (`__p_LowerHex` where the
                    // program defines a LowerHex of its own))
                    // (`{:p}` of a reference / raw pointer / Box: its address; of one to a slice / str, the address and
                    // length; to a `dyn`, the address and the vtable's; of another type, its Pointer impl below)
                    let slice_ptr = matches!(t, Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) if matches!(*i, Ty::Slice(_) | Ty::Str));
                    let dyn_ptr = matches!(t, Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) if matches!(*i, Ty::Dyn(_)));
                    // (and of a fn pointer, its address as core's `impl<F: FnPtr> Pointer for F` writes it)
                    let ptr_fmt = spec.radix == 7
                        && matches!(t, Ty::Ref(..) | Ty::Ptr(..) | Ty::Box(_) | Ty::Fn(_))
                        && (!t.is_fat()
                            || slice_ptr && self.prog.index.contains_key("__exr_fmt_fat_ptr")
                            || dyn_ptr && self.prog.index.contains_key("__exr_fmt_dyn_ptr"))
                        && self.prog.index.contains_key("__exr_fmt_ptr");
                    let radix_tr = if !*debug && spec.radix != 0 && !ptr_fmt && (spec.radix == 7 || !(pt.is_int() || (pt.is_float() && spec.radix >= 5))) {
                        let tr = match spec.radix {
                            1 => "LowerHex",
                            2 => "UpperHex",
                            3 => "Binary",
                            4 => "Octal",
                            5 => "LowerExp",
                            6 => "UpperExp",
                            _ => "Pointer",
                        };
                        let shadowed = format!("__p_{tr}");
                        let tn = if self.prog.traits.contains_key(&shadowed) { shadowed } else { tr.to_string() };
                        let h = format!("__exr_fmt_{}", tr.to_ascii_lowercase());
                        if !self.prog.index.contains_key(&h) || !self.prog.implements(pt, &tn) {
                            // (a type parameter's that surely lacks it, by its bounds alone: whatever the parameter is)
                            if self.env_rigid && self.user_code && self.prog.is_placeholder_ty(pt) && !self.prog.tdb.user_assoc_placeholder(self.prog, pt)
                                && self.prog.tdb.placeholder_lacks_fmt(self.prog, pt, tr)
                            {
                                return err(asp, format!("the trait bound `{}: {tr}` is not satisfied {}", crate::traits::display_ty(self.prog, pt), super::RIGID_FMT_BOUND));
                            }
                            return err(asp, format!("the trait bound `{}: {tr}` is not satisfied (E0277)", self.prog.tn(pt)));
                        }
                        Some(h)
                    } else {
                        None
                    };
                    if radix_tr.is_none() && !ptr_debug && !ptr_fmt && !self.fmt_ok(t, *debug) {
                        let tr = if *debug { "Debug" } else { "Display" };
                        // (a type parameter's that surely lacks it: whatever the parameter is)
                        if let Some(x) = self.fmt_placeholder_lacking(t, *debug, 0) {
                            return err(asp, format!("`{}` doesn't implement `{tr}` {}", crate::traits::display_ty(self.prog, x), super::RIGID_FMT_BOUND));
                        }
                        return err(asp, format!("`{}` doesn't implement `{tr}`", self.prog.tn(t)));
                    }
                    if *debug && radix_tr.is_none() && !ptr_debug && !ptr_fmt && let Some((a, b)) = self.debug_impl_unmet(t) {
                        return Err(self.at(asp, format!("the trait bound `{}: {b}` is not satisfied (E0277)", self.prog.tn(a))));
                    }
                    // (`{:?}` of `S(X)` with `#[derive(Debug)] struct S<T>`: the derive's `T: Debug`, which X has not)
                    if *debug && radix_tr.is_none() && !ptr_debug && !ptr_fmt && let Some(x) = self.debug_lacking(t, true, 0) {
                        return err(asp, self.debug_lacking_error(x));
                    }
                    if *spec != cur || spec.width_arg.is_some() || spec.prec_arg.is_some() {
                        let c = |this: &mut Self, ty: Type, x: i64| this.b.ins().iconst(ty, x);
                        let w = match spec.width_arg {
                            Some(k) => {
                                let Some(&(wv, wt, wsp)) = vals.get(k) else {
                                    return err(span, "missing width argument");
                                };
                                self.same(wsp, wt, Ty::Usize)?;
                                self.b.ins().load(types::I64, mf(), wv, 0)
                            }
                            None => c(self, types::I64, spec.width as i64),
                        };
                        let fill = c(self, types::I32, spec.fill as i64);
                        let al = c(self, types::I8, spec.align as i64);
                        let fl = c(self, types::I8, spec.flags as i64);
                        let pr = match spec.prec_arg {
                            Some(k) => {
                                let Some(&(pv, pt, psp)) = vals.get(k) else {
                                    return err(span, "missing precision argument");
                                };
                                self.same(psp, pt, Ty::Usize)?;
                                self.b.ins().load(types::I64, mf(), pv, 0)
                            }
                            None => c(self, types::I64, spec.prec.unwrap_or(0) as i64),
                        };
                        let hp = c(self, types::I8, spec.prec.is_some() as i64);
                        let rx = c(self, types::I8, spec.radix as i64);
                        self.call_named(
                            "__exr_fmt_spec",
                            vec![Ty::Unit],
                            &[
                                (f, fref),
                                (w, Ty::Usize),
                                (fill, Ty::Char),
                                (al, Ty::U8),
                                (fl, Ty::U8),
                                (pr, Ty::Usize),
                                (hp, Ty::Bool),
                                (rx, Ty::U8),
                            ],
                            span,
                        )?;
                        cur = spec.clone();
                    }
                    if ptr_fmt {
                        let a = self.load_pointer_word(v, 0);
                        if dyn_ptr {
                            let vt = self.load_fat_metadata(v, 0);
                            self.call_named("__exr_fmt_dyn_ptr", vec![Ty::Unit], &[(f, fref), (a, Ty::Usize), (vt, Ty::Usize)], span)?;
                        } else if t.is_fat() {
                            let n = self.load_fat_metadata(v, 0);
                            self.call_named("__exr_fmt_fat_ptr", vec![Ty::Unit], &[(f, fref), (a, Ty::Usize), (n, Ty::Usize)], span)?;
                        } else {
                            self.call_named("__exr_fmt_ptr", vec![Ty::Unit], &[(f, fref), (a, Ty::Usize)], span)?;
                        }
                        continue;
                    }
                    if ptr_debug {
                        let (mut pv, mut rt) = (v, t);
                        while let Ty::Ref(_, i) = rt {
                            pv = self.load_pointer_word(pv, 0);
                            rt = *i;
                        }
                        let a = self.load_pointer_word(pv, 0);
                        self.call_named("__exr_fmt_ptr", vec![Ty::Unit], &[(f, fref), (a, Ty::Usize)], span)?;
                        continue;
                    }
                    // (`{:x}` / `{:X}` / `{:b}` / `{:o}` of a signed number, `{:x?}` too: its bits, written as the
                    // unsigned type of its width, as std's: `{:x}` of `-1i8` is `ff`, not `-1`)
                    if (1..=4).contains(&spec.radix) && pt.is_int() && pt.signed() {
                        let ut = match pt {
                            Ty::I8 => Ty::U8,
                            Ty::I16 => Ty::U16,
                            Ty::I32 => Ty::U32,
                            Ty::I64 => Ty::U64,
                            Ty::I128 => Ty::U128,
                            _ => Ty::Usize,
                        };
                        let (mut pv, mut rt) = (v, t);
                        while let Ty::Ref(_, i) = rt {
                            pv = self.load_pointer_word(pv, 0);
                            rt = *i;
                        }
                        let g = if *debug { "__exr_debug" } else { "__exr_display" };
                        self.call_named(g, vec![ut], &[(pv, Ty::Ref(false, intern(ut))), (f, fref)], span)?;
                        continue;
                    }
                    if let Some(h) = &radix_tr {
                        let (mut pv, mut rt) = (v, t);
                        while let Ty::Ref(_, i) = rt {
                            pv = self.load_pointer_word(pv, 0);
                            rt = *i;
                        }
                        self.call_named(h, vec![rt], &[(pv, Ty::Ref(false, intern(rt))), (f, fref)], span)?;
                        continue;
                    }
                    // `{:e}` / `{:E}`: a number in exponent notation (the prelude's __exr_fmt_exp), also behind
                    // references, as core's `impl<T: LowerExp> LowerExp for &T` passes it on (`{:e}` of `&1500.0` is
                    // `1.5e3`)
                    if matches!(spec.radix, 5 | 6) && (pt.is_int() || pt.is_float()) {
                        let (mut v, mut t) = (v, t);
                        while let Ty::Ref(_, i) = t {
                            v = self.load_pointer_word(v, 0);
                            t = *i;
                        }
                        let ct = clif_ty(t).unwrap();
                        let x = self.load_scalar(t, ct, v, 0);
                        let up = self.b.ins().iconst(types::I8, (spec.radix == 6) as i64);
                        if t.is_float() {
                            let x = if t == Ty::F32 { self.b.ins().fpromote(types::F64, x) } else { x };
                            let is32 = self.b.ins().iconst(types::I8, (t == Ty::F32) as i64);
                            self.call_named("__exr_fmt_exp", vec![Ty::Unit], &[(f, fref), (x, Ty::F64), (is32, Ty::Bool), (up, Ty::Bool)], span)?;
                        } else {
                            // (pass the absolute value as a u128)
                            let w = if ct == types::I128 {
                                x
                            } else if t.signed() {
                                self.b.ins().sextend(types::I128, x)
                            } else {
                                self.b.ins().uextend(types::I128, x)
                            };
                            let z = self.int_const(Ty::I128, 0);
                            let neg = if t.signed() { self.b.ins().icmp(IntCC::SignedLessThan, w, z) } else { self.b.ins().iconst(types::I8, 0) };
                            let nw = self.b.ins().ineg(w);
                            let mag = self.b.ins().select(neg, nw, w);
                            self.call_named("__exr_fmt_exp_int", vec![Ty::Unit], &[(f, fref), (mag, Ty::U128), (neg, Ty::Bool), (up, Ty::Bool)], span)?;
                        }
                        continue;
                    }
                    // (`&dyn Display` / `Box<dyn Debug>`: the trait object's own `fmt`)
                    let (mut dv, mut dt) = (v, t);
                    // (dv is the address of a value of type dt; a fat pointer's value is its (data, vtable) pair's
                    // address, so `&Box<dyn ..>` is loaded once to reach the pair)
                    while let Ty::Ref(_, i @ (Ty::Ref(..) | Ty::Box(_))) = dt {
                        dv = self.load_pointer_word(dv, 0);
                        dt = *i;
                    }
                    if let Ty::Ref(_, Ty::Dyn(s)) | Ty::Box(Ty::Dyn(s)) = dt
                        && self.box_fmt(dt, *debug).is_none()
                    {
                        if *debug && self.prog.dyn_any_debug(s) {
                            let l = self.str_const("Any { .. }");
                            self.call_named("__exr_fmt_lit", vec![Ty::Unit], &[(f, fref), (l, str_ref)], span)?;
                            continue;
                        }
                        if let Some((id, need_static)) = self.dyn_impl_fmt(s, *debug) {
                            if need_static {
                                if self.inline_depth == 0 { self.rg_late_on(); }
                                let region = self.rg_on().then(|| self.rt_expr(all[*arg])).flatten()
                                    .and_then(|(_, tree)| tree.last().copied());
                                if let Some(region) = region {
                                    self.rg.edge(region, super::regionck::STATIC, asp);
                                } else if !self.rg.rerun {
                                    return err(asp, "the formatter requires a `'static` trait object");
                                }
                            }
                            self.call_dyn_impl_fmt(id, dv, f)?;
                            continue;
                        }
                        if self.dyn_has_fmt(s, *debug) {
                            self.scopes.push(vec![]);
                            // (seen as `&dyn ..`: a Box is not dropped here)
                            self.bind("__exr_dv".into(), Ty::Ref(false, intern(Ty::Dyn(s))), Some(dv));
                            self.bind("__exr_df".into(), fref, Some(f));
                            let e = self.keep_expr(mcall(path_expr("__exr_dv"), "fmt", vec![path_expr("__exr_df")]));
                            let name = if *debug { "Debug" } else { "Display" };
                            self.explicit_traits.insert(e as *const Expr as usize, name.to_string());
                            let r = self.expr(e, None);
                            self.scopes.pop();
                            r?;
                            continue;
                        }
                    }
                    let g = if *debug { "__exr_debug" } else { "__exr_display" };
                    self.call_named(g, vec![t], &[(v, Ty::Ref(false, intern(t))), (f, fref)], span)?;
                }
            }
        }
        if let Some((wt, values, result, done)) = stream {
            self.call_named("__exr_io_piece", vec![wt], &values, span)?;
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(done);
            return Ok(result);
        }
        if let Some((dest, value, ty, object, trait_name)) = dyn_writer {
            let text = owned_string.unwrap();
            self.own_temp_at(text, sty);
            let (args, args_ty) = self.call_named("__exr_fmt_arguments", vec![Ty::Unit], &[(text, Ty::Ref(false, intern(sty)))], span)?;
            self.scopes.push(vec![]);
            self.bind("__exr_write_args".into(), args_ty, args);
            // (a `Box<dyn Write>`: its pair, as a `&mut dyn Write` of a local of the call's own, which the vtable call
            // borrows. The Box is borrowed for the arguments already (bk_fmt_dest), and is not moved or dropped here)
            let (dest, ty) = match ty {
                Ty::Box(inner) => {
                    let by_ref = Ty::Ref(true, inner);
                    self.bind("__exr_write_dest".into(), by_ref, Some(value));
                    (&*self.keep_expr(path_expr("__exr_write_dest")), by_ref)
                }
                _ => (dest, ty),
            };
            let call = self.keep_expr(mcall(dest.clone(), "write_fmt", vec![path_expr("__exr_write_args")]));
            self.explicit_traits.insert(call as *const Expr as usize, trait_name.into());
            let result = self.dyn_method_call_on(value, object, call, Some(ty), None, None, None);
            self.scopes.pop();
            return result;
        }
        if let Some((wv, wt, id, takes_arguments)) = writer {
            let s = owned_string.unwrap();
            let recv = (wv, Ty::Ref(true, intern(wt)));
            if takes_arguments {
                self.own_temp_at(s, sty);
                let (args, args_ty) = self.call_named("__exr_fmt_arguments", vec![Ty::Unit], &[(s, Ty::Ref(false, intern(sty)))], span)?;
                let values = [recv, (args.unwrap(), args_ty)];
                if self.prog.sigs[id as usize].trait_of.as_deref() == Some("Write") {
                    let name = self.prog.names[id as usize].clone();
                    return self.call_named(&name, vec![wt], &values, span);
                }
                return self.call_fn_vals(id, &values, span);
            }
            let str_ref = Ty::Ref(false, intern(Ty::Str));
            let (sv, _) = self.call_named("String::as_str", vec![], &[(s, Ty::Ref(false, intern(sty)))], span)?;
            let r = self.call_fn_vals(id, &[recv, (sv.unwrap(), str_ref)], span)?;
            self.own_temp_at(s, sty);
            return Ok(r);
        }
        match name {
            "format" => Ok((owned_string, sty)),
            "print" | "println" | "eprint" | "eprintln" => {
                let s = owned_string.unwrap();
                let pf = if name.starts_with('e') { "__exr_eprint" } else { "__exr_print" };
                self.call_named(pf, vec![Ty::Unit], &[(s, Ty::Ref(false, intern(sty)))], span)?;
                self.own_temp_at(s, sty);
                Ok((None, Ty::Unit))
            }
            _ => self.call_named("__exr_fmt_ok", vec![Ty::Unit], &[], span),
        }
    }

    /// Evaluates each argument of a format macro once and makes it an address (stops there if one diverges: vals then comes up short)
    pub(crate) fn fmt_eval_args(
        &mut self,
        all: &[&Expr],
        width_args: &[usize],
        vals: &mut Vec<(Value, Ty, Sp)>,
        dest: Option<&Expr>,
    ) -> R<()> {
        // (format_args! takes a reference to each argument in turn, all held until the text is made: a later
        // argument that changes, moves or mutably borrows an earlier one's place is E0506 / E0505 / E0502,
        // `println!("{:?} {}", v, { v.push(1); 1 })`. Only where a later one may do so: not a place, `&place` or literal)
        // (`write!(s, ..)` is `s.write_fmt(format_args!(..))`: a two-phase borrow of s, reserved while the arguments
        // are evaluated and taken once they are, while they are all held: `write!(s, "{}", { s.push('a'); 1 })` is
        // E0499, `write!(s, "{}", s)` E0502)
        let t0 = self.bk.call_temps.len();
        let reserved = dest.and_then(|d| self.bk_fmt_dest(d));
        let dest_held = reserved.is_some();
        let hold = self.bk_on() && (dest_held || all.iter().skip(1).any(|a| !fmt_arg_inert(a)));
        let r = self.fmt_eval_args_held(all, width_args, vals, hold, dest_held);
        if let (Ok(()), Some((p, tid, sp, true))) = (&r, reserved) {
            self.bk_ev(borrowck::Ev::Acc(borrowck::BPlace { local: tid, proj: vec![] }, borrowck::Acc::Read, SP));
            self.bk_ev(borrowck::Ev::Dead(tid, SP));
            if let Some(t) = self.bk.call_temps.iter_mut().rev().find(|t| **t == tid) {
                *t = u32::MAX;
            }
            let ln = self.bk.loans.len() as u32;
            self.bk.loans.push(borrowck::Loan { place: p.clone(), mutable: true, sp, at: sp, quiet: false, capture: false });
            self.bk.add_activation(ln);
            self.bk_ev(borrowck::Ev::Acc(p, borrowck::Acc::Borrow(ln), sp));
        }
        if hold || dest_held {
            self.bk_call_temps_end(t0);
        }
        r
    }

    /// The destination of `write!(d, ..)` with d of a type that writes nothing itself but derefs mutably to one that
    /// does (a `Box<String>`, a `RefMut<String>`, a guard of the program's): the place `*d`, as rustc's method call
    /// `d.write_fmt(..)` reaches the writer through the deref, which bk_fmt_dest borrows for the arguments (a Box's
    /// two-phase, an overloaded `deref_mut`'s before them: `write!(b, "{}", { drop(b); 1 })` is E0505). d is not
    /// evaluated twice (`write!(c.borrow_mut(), ..)`)
    fn fmt_deref_dest<'e>(&mut self, d: &'e Expr) -> &'e Expr {
        let (fty, sty) = (self.formatter_ty().ok(), self.string_ty().ok());
        let writes = |cx: &Self, t: Ty| {
            Some(t) == fty
                || Some(t) == sty
                || matches!(t, Ty::Struct(s) if cx.prog.std_method(s, "write_str").is_some())
                || cx.prog.trait_fn_for("Write", "write_fmt", t).is_some()
        };
        // (through a `&mut` too: `write!(b, ..)` of a `b: &mut Box<String>` is `**b`)
        let (ty, by_ref) = match self.peek(d) {
            Some(Ty::Ref(true, inner)) => (Some(*inner), true),
            t => (t, false),
        };
        let target = match ty {
            // (a Box's: `write!(b, ..)` of a `Box<String>`. Not a `Box<dyn Write>`'s, which the destination's object
            // path writes through as it is, the Box's pair being the object's (`*b` is unsized))
            Some(Ty::Box(Ty::Dyn(_))) => None,
            Some(Ty::Box(inner)) => Some(*inner),
            Some(t @ Ty::Struct(sid)) if !writes(self, t) && self.prog.std_method(sid, "deref_mut").is_some() => self.deref_target(sid),
            _ => None,
        };
        match target {
            Some(target) if writes(self, target) => {
                let mut place = d.clone();
                for _ in 0..1 + by_ref as usize {
                    place = Expr::Unary("*".into(), Box::new(place), Default::default());
                }
                self.keep_expr(place)
            }
            _ => d,
        }
    }

    /// The destination of `write!(d, ..)`, a place: the reservation of its two-phase `&mut` borrow (of d, or of `*d` with
    /// d: `&mut W`), a shared loan held by a call temporary until the arguments are evaluated (fmt_eval_args; true: to
    /// be taken then). An element of an overloaded index (`v[0]` of a Vec) is `*v.index_mut(0)`, whose `&mut` borrow of v
    /// is made before the arguments: `write!(v[0], "{}", v.len())` is E0502. So is `*g` through an overloaded
    /// `DerefMut` (`*g.deref_mut()`, fmt_deref_dest): `write!(g, "{}", g.0.len())` is E0502
    fn bk_fmt_dest(&mut self, d: &Expr) -> Option<(borrowck::BPlace, u32, Sp, bool)> {
        let d = strip_paren(d);
        if !self.bk_on() || self.bk.level < 2 {
            return None;
        }
        // (`write!(&mut s, ..)`: the `&mut` borrow of s, made before the arguments and held until they are evaluated, as
        // rustc's `(&mut s).write_fmt(..)` holds it: `write!(&mut s, "{}", { drop(s); 1 })` is E0505 at the move)
        if let Expr::Ref(true, x) = d
            && is_place_expr(strip_paren(x))
            && let Some((p, _)) = self.bk_place(strip_paren(x))
        {
            let sp = err_pos(d);
            let ln = self.bk.loans.len() as u32;
            self.bk.loans.push(borrowck::Loan { place: p.clone(), mutable: true, sp, at: sp, quiet: false, capture: false });
            self.bk_ev(borrowck::Ev::Acc(p.clone(), borrowck::Acc::Borrow(ln), sp));
            self.bk_call_temp(&[borrowck::Src::Loan(ln)], true);
            let tid = *self.bk.call_temps.last()?;
            return Some((p, tid, sp, false));
        }
        if !is_place_expr(d) {
            return None;
        }
        let deref_mut = match d {
            Expr::Unary(op, x, _) if op == "*" => self
                .bk_place(x)
                .filter(|(_, t)| matches!(t, Some(Ty::Struct(sid)) if self.prog.std_method(*sid, "deref_mut").is_some())),
            _ => None,
        };
        let is_deref_mut = deref_mut.is_some();
        let (mut p, t) = match deref_mut {
            Some(pt) => pt,
            None => self.bk_place(d)?,
        };
        // (a `Box<dyn Write>` through a `&`, `r: &Box<dyn Write>` / `&&mut Box<dyn Write>`: the Box, which the
        // destination's object path writes through as it is, borrowed mutably through each reference. E0596 at the
        // destination, as rustc's `&mut *r` of the call)
        let mut inner = t?;
        let mut shared = false;
        while let Ty::Ref(m, i) = inner {
            shared |= !m;
            inner = *i;
        }
        if shared && matches!(inner, Ty::Box(Ty::Dyn(_))) {
            let mut inner = t?;
            while let Ty::Ref(m, i) = inner {
                p.proj.push(borrowck::ref_deref(m));
                inner = *i;
            }
            let sp = err_pos(d);
            let ln = self.bk.loans.len() as u32;
            self.bk.loans.push(borrowck::Loan { place: p.clone(), mutable: true, sp, at: sp, quiet: false, capture: false });
            self.bk_ev(borrowck::Ev::Acc(p, borrowck::Acc::Borrow(ln), sp));
            return None;
        }
        match t? {
            Ty::Ref(true, _) => p.proj.push(borrowck::ref_deref(true)),
            Ty::Ref(..) | Ty::Ptr(..) => return None,
            _ => {}
        }
        let overloaded = is_deref_mut || matches!(d, Expr::Index(b, _, _) if matches!(self.peek(b).map(|t| self.strip_refs(t)), Some(Ty::Struct(_))));
        let sp = err_pos(d);
        let ln = self.bk.loans.len() as u32;
        self.bk.loans.push(borrowck::Loan { place: p.clone(), mutable: overloaded, sp, at: sp, quiet: false, capture: false });
        if !overloaded {
            self.bk.reserved.push(ln);
        }
        self.bk_ev(borrowck::Ev::Acc(p.clone(), borrowck::Acc::Borrow(ln), sp));
        self.bk_call_temp(&[borrowck::Src::Loan(ln)], true);
        let tid = *self.bk.call_temps.last()?;
        Some((p, tid, sp, !overloaded))
    }

    fn fmt_eval_args_held(&mut self, all: &[&Expr], width_args: &[usize], vals: &mut Vec<(Value, Ty, Sp)>, hold: bool, all_held: bool) -> R<()> {
        for (ai, a) in all.iter().enumerate() {
            if hold && (all_held || ai + 1 < all.len()) {
                // (`&place`, `&&place` too: what the reference holds is the place's loan)
                let mut pe = strip_paren(a);
                while let Expr::Ref(false, x) = pe {
                    pe = strip_paren(x);
                }
                if let Some((p, pt)) = Some(pe).filter(|x| is_place_expr(x)).and_then(|x| self.bk_place(x)) {
                    let sp = err_pos(a);
                    let ln = self.bk.loans.len() as u32;
                    // (and what a reference the place is reached through holds, or the place's value holds: the
                    // reference to it keeps that borrowed, `let r = &v; println!("{:?} {}", r, { v.push(1); 1 })`, `*r`)
                    let mut srcs = vec![borrowck::Src::Loan(ln)];
                    let through = p.proj.iter().any(|x| matches!(x, borrowck::Proj::Shr | borrowck::Proj::Over | borrowck::Proj::Deref(false)));
                    if self.bk.locals[p.local as usize].refs && (through || pt.is_some_and(|t| self.bk_ty(t).1)) {
                        srcs.push(borrowck::Src::Local(p.local));
                    }
                    self.bk.loans.push(borrowck::Loan { place: p.clone(), mutable: false, sp, at: sp, quiet: true, capture: false });
                    self.bk_ev(borrowck::Ev::Acc(p, borrowck::Acc::Borrow(ln), sp));
                    self.bk_call_temp_all(&srcs);
                }
            }
            let (v, t) = if is_place_expr(a) {
                // Formatting takes an implicit shared reference to each place.
                let place = self.place(a)?;
                self.check_packed_reference(a, place.ty())?;
                match place {
                    Place::Mem(p, o, t) => (self.addr_plus(p, o), t),
                    Place::Var(var, t) => {
                        let x = self.b.use_var(var);
                        let ss = self.slot(t);
                        self.b.ins().stack_store(x, ss, 0);
                        (self.b.ins().stack_addr(PTR, ss, 0), t)
                    }
                    Place::Zst(t) => (self.b.ins().iconst(PTR, 0), t),
                }
            } else {
                let exp = width_args.contains(&ai).then_some(Ty::Usize);
                let (v, t) = self.expr(a, exp)?;
                if t == Ty::Never {
                    return Ok(());
                }
                // (a value that holds references holds what it borrows until then: `s.as_str()`, `v.first()`. Its
                // shared loans only: a call's `&mut` receiver or argument need not be what its result holds,
                // `Pin::new(&mut r).poll(cx)`)
                if hold && (all_held || ai + 1 < all.len()) && self.bk_ty(t).1 {
                    let mut d = vec![];
                    self.bk_direct_through(a, &mut d);
                    d.retain(|s| match *s {
                        borrowck::Src::Loan(l) => !self.bk.loans[l as usize].mutable,
                        borrowck::Src::Local(l) => matches!(self.bk.locals[l as usize].ty, Ty::Ref(false, _)),
                    });
                    self.bk_call_temp_all(&d);
                }
                let v = match v {
                    Some(v) if t.is_agg() => {
                        self.own_temp_at(v, t);
                        v
                    }
                    Some(v) => {
                        let ss = self.slot(t);
                        self.b.ins().stack_store(v, ss, 0);
                        let a = self.b.ins().stack_addr(PTR, ss, 0);
                        if self.needs_drop(t) {
                            self.own_temp_at(a, t);
                        }
                        a
                    }
                    None => self.b.ins().iconst(PTR, 0),
                };
                (v, t)
            };
            vals.push((v, t, SP));
        }
        Ok(())
    }

    /// `x.to_string()` (a type implementing Display): the same as `format!("{}", x)`
    pub(crate) fn to_string_value(&mut self, recv: &Expr, span: Sp) -> R<V> {
        // (build the arguments of `format!("{}", recv)`: recv is passed as is (so that the type table can be looked up))
        let _ = span;
        let fmt = self.keep_expr(Expr::Lit("\"{}\"".to_string(), crate::parse::Pos::default()));
        self.fmt_macro_args(vec![fmt, recv], "format")
    }

    /// The body of `__exr_display::<T>` / `__exr_debug::<T>`
    pub(crate) fn fmt_glue_body(&mut self, sig: &FnSig, debug: bool) -> R<()> {
        let entry = self.b.create_block();
        self.b.switch_to_block(entry);
        self.b.seal_block(entry);
        let ps = self.entry_params(sig);
        let (x, f) = (ps[0], ps[1]);
        let Some(Ty::Ref(_, t)) = sig.params.first() else {
            return Err("internal: bad fmt glue signature".into());
        };
        let t = **t;
        let fty = self.formatter_ty()?;
        let fref = Ty::Ref(true, intern(fty));
        let span = SP;
        let str_ref = Ty::Ref(false, intern(Ty::Str));
        let me = if debug { "__exr_debug" } else { "__exr_display" };
        if let Some(id) = self.reference_fmt(t, debug).or_else(|| self.box_fmt(t, debug)) {
            self.call_dyn_impl_fmt(id, x, f)?;
            self.b.ins().return_(&[]);
            return Ok(());
        }
        // Fat references and boxes already store the pointer and metadata that the referent's `fmt` takes.
        let t = match t {
            Ty::Ref(_, d) | Ty::Box(d) if d.is_dst_struct() => *d,
            Ty::Ref(_, d @ Ty::Dyn(s)) | Ty::Box(d @ Ty::Dyn(s)) if !(debug && self.prog.dyn_any_debug(s)) && (self.dyn_impl_fmt(s, debug).is_some() || self.dyn_has_fmt(s, debug)) => *d,
            _ => t,
        };
        match t {
            // (core::arch's vector, as std's Debug of the integer form: `__m128i(lo, hi)`, its 64-bit lanes as i64.
            // `__m128` / `__m128d` are the same type here, so they print as `__m128i` does)
            Ty::Vec(bits) if debug => {
                let nm = self.str_const(&format!("__m{bits}i"));
                let kind = self.b.ins().iconst(types::I8, 1);
                self.call_named("__exr_dbg_begin", vec![Ty::Unit], &[(f, fref), (nm, str_ref), (kind, Ty::U8)], span)?;
                let lanes = bits as usize / 64;
                for i in 0..lanes {
                    let iv = self.b.ins().iconst(types::I64, i as i64);
                    let key = self.str_const("");
                    self.call_named("__exr_dbg_item", vec![Ty::Unit], &[(f, fref), (iv, Ty::Usize), (key, str_ref)], span)?;
                    let a = self.addr_plus(x, 8 * i as i32);
                    self.call_named("__exr_debug", vec![Ty::I64], &[(a, Ty::Ref(false, intern(Ty::I64))), (f, fref)], span)?;
                    self.call_named("__exr_dbg_item_end", vec![Ty::Unit], &[(f, fref)], span)?;
                }
                let n = self.b.ins().iconst(types::I64, lanes as i64);
                let tf = self.b.ins().iconst(types::I8, 0);
                self.call_named("__exr_dbg_end", vec![Ty::Unit], &[(f, fref), (n, Ty::Usize), (kind, Ty::U8), (tf, Ty::Bool)], span)?;
            }
            t if t.bits() == 128 => {
                let v = self.b.ins().load(types::I128, mf(), x, 0);
                let (mag, neg) = if t.signed() {
                    let z = self.int_const(t, 0);
                    let neg = self.b.ins().icmp(IntCC::SignedLessThan, v, z);
                    let n = self.b.ins().ineg(v);
                    (self.b.ins().select(neg, n, v), neg)
                } else {
                    (v, self.b.ins().iconst(types::I8, 0))
                };
                self.call_named("__exr_fmt_int128", vec![Ty::Unit], &[(f, fref), (mag, Ty::U128), (neg, Ty::Bool)], span)?;
            }
            t if t.is_int() => {
                let ct = clif_ty(t).unwrap();
                let v = self.load_scalar(t, ct, x, 0);
                let v64 = if ct == types::I64 {
                    v
                } else if t.signed() {
                    self.b.ins().sextend(types::I64, v)
                } else {
                    self.b.ins().uextend(types::I64, v)
                };
                let (mag, neg) = if t.signed() {
                    let neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, v64, 0);
                    let n = self.b.ins().ineg(v64);
                    (self.b.ins().select(neg, n, v64), neg)
                } else {
                    (v64, self.b.ins().iconst(types::I8, 0))
                };
                self.call_named("__exr_fmt_int", vec![Ty::Unit], &[(f, fref), (mag, Ty::U64), (neg, Ty::Bool)], span)?;
            }
            t if t.is_float() => {
                let v = self.b.ins().load(clif_ty(t).unwrap(), mf(), x, 0);
                let v = if t == Ty::F32 { self.b.ins().fpromote(types::F64, v) } else { v };
                let is32 = self.b.ins().iconst(types::I8, (t == Ty::F32) as i64);
                let dbg = self.b.ins().iconst(types::I8, debug as i64);
                self.call_named("__exr_fmt_float", vec![Ty::Unit], &[(f, fref), (v, Ty::F64), (is32, Ty::Bool), (dbg, Ty::Bool)], span)?;
            }
            Ty::Bool => {
                let v = self.b.ins().load(types::I8, mf(), x, 0);
                let h = if debug { "__exr_fmt_bool" } else { "__exr_fmt_bool" };
                self.call_named(h, vec![Ty::Unit], &[(f, fref), (v, Ty::Bool)], span)?;
            }
            Ty::Char => {
                let v = self.b.ins().load(types::I32, mf(), x, 0);
                let h = if debug { "__exr_fmt_char_debug" } else { "__exr_fmt_char" };
                self.call_named(h, vec![Ty::Unit], &[(f, fref), (v, Ty::Char)], span)?;
            }
            // Formatting ! is unreachable, including the Err payload
            // of an Ok value after map_err(|e| panic!("{}", e)).
            Ty::Never => {}
            Ty::Unit => {
                let l = self.str_const("()");
                self.call_named("__exr_fmt_lit", vec![Ty::Unit], &[(f, fref), (l, str_ref)], span)?;
            }
            // x: &str (the address of the fat pointer)
            Ty::Str => {
                let h = if debug { "__exr_fmt_str_debug" } else { "__exr_fmt_str" };
                self.call_named(h, vec![Ty::Unit], &[(f, fref), (x, str_ref)], span)?;
            }
            // (a `Box<str>` is the same pair)
            Ty::Ref(_, Ty::Str) | Ty::Box(Ty::Str) => {
                let h = if debug { "__exr_fmt_str_debug" } else { "__exr_fmt_str" };
                self.call_named(h, vec![Ty::Unit], &[(f, fref), (x, str_ref)], span)?;
            }
            Ty::Ref(_, i) | Ty::Box(i) if !t.is_fat() => {
                let p = self.load_pointer_word(x, 0);
                self.call_named(me, vec![*i], &[(p, Ty::Ref(false, intern(*i))), (f, fref)], span)?;
            }
            // (a `dyn Any` inside a value: `Err(Box<dyn Any + Send>)`, std's `Any { .. }`)
            Ty::Ref(_, Ty::Dyn(s)) | Ty::Box(Ty::Dyn(s)) if debug && self.prog.dyn_any_debug(s) => {
                let l = self.str_const("Any { .. }");
                self.call_named("__exr_fmt_lit", vec![Ty::Unit], &[(f, fref), (l, str_ref)], span)?;
            }
            // &[T] / &mut [T]: the sequence of elements (x: `&[T]` itself, as for `str`, when the glue is
            // `__exr_debug::<[T]>` (`Rc<[T]>`'s Debug))
            Ty::Ref(_, Ty::Slice(e)) | Ty::Box(Ty::Slice(e)) => {
                let p = self.load_pointer_word(x, 0);
                let n = self.load_fat_metadata(x, 0);
                self.fmt_list(f, p, n, **e, me)?;
            }
            // (x: `&dyn Tr` itself, the glue's `__exr_debug::<dyn Tr>` (`Rc<dyn Debug>`'s Debug): the trait object's own
            // `fmt`)
            Ty::Dyn(s) if debug && self.prog.dyn_any_debug(s) => {
                let l = self.str_const("Any { .. }");
                self.call_named("__exr_fmt_lit", vec![Ty::Unit], &[(f, fref), (l, str_ref)], span)?;
            }
            // (the program's impl for the object, `impl Debug for dyn Shape`. One for the `'static` objects alone is
            // called too: the glue does not see the object's lifetime, which the format site checks where it writes
            // the object itself (`{:?}` of a `&'a dyn Shape`), and a field's `Box<dyn Shape>` is `'static`)
            Ty::Dyn(s) if let Some((id, _)) = self.dyn_impl_fmt(s, debug) => {
                self.call_dyn_impl_fmt(id, x, f)?;
            }
            Ty::Dyn(s) if self.dyn_has_fmt(s, debug) => {
                self.scopes.push(vec![]);
                self.bind("__exr_dv".into(), Ty::Ref(false, intern(Ty::Dyn(s))), Some(x));
                self.bind("__exr_df".into(), fref, Some(f));
                let e = self.keep_expr(mcall(path_expr("__exr_dv"), "fmt", vec![path_expr("__exr_df")]));
                self.explicit_traits.insert(e as *const Expr as usize, if debug { "Debug" } else { "Display" }.to_string());
                let r = self.expr(e, None);
                self.scopes.pop();
                r?;
            }
            Ty::Slice(e) if debug => {
                let p = self.load_pointer_word(x, 0);
                let n = self.load_fat_metadata(x, 0);
                self.fmt_list(f, p, n, *e, me)?;
            }
            // (a raw pointer that is a field or an element: what `{:?}` of the pointer itself writes)
            Ty::Fn(_) if debug && self.ptr_debug_helper(false, false).is_some() => {
                let a = self.load_pointer_word(x, 0);
                self.call_named("__exr_fmt_ptr", vec![Ty::Unit], &[(f, fref), (a, Ty::Usize)], span)?;
            }
            Ty::Ptr(_, i) if debug && self.ptr_debug_helper(i.is_unsized(), matches!(*i, Ty::Dyn(_))).is_some() => {
                let h = self.ptr_debug_helper(i.is_unsized(), matches!(*i, Ty::Dyn(_))).unwrap();
                let a = self.load_pointer_word(x, 0);
                let mut args = vec![(f, fref), (a, Ty::Usize)];
                if i.is_unsized() {
                    args.push((self.load_fat_metadata(x, 0), Ty::Usize));
                }
                self.call_named(h, vec![Ty::Unit], &args, span)?;
            }
            Ty::Array(e, n) => {
                let n = self.b.ins().iconst(types::I64, n as i64);
                self.fmt_list(f, x, n, *e, me)?;
            }
            // (a type parameter's placeholder, which fmt_ok takes by its bounds: the glue of a placeholder instance, which
            // zustc check makes and never runs)
            Ty::Struct(sid) if self.prog.is_placeholder(sid) && !self.prog.index.contains_key(&format!("{}::<{}>::fmt", self.prog.structs[sid as usize].name, if debug { "Debug" } else { "Display" })) => {
                self.b.ins().trap(TrapCode::unwrap_user(1));
                return Ok(());
            }
            Ty::Struct(sid) => {
                let b = self.prog.base_of(sid);
                let tr = if debug { "Debug" } else { "Display" };
                let bname = self.prog.structs[b as usize].name.clone();
                let mname = format!("{bname}::<{tr}>::fmt");
                if let Some(&m) = self.prog.index.get(&mname) {
                    // Hand-written (and prelude) impls
                    let ms = &self.prog.sigs[m as usize];
                    let mut fid = m;
                    if ms.is_generic() {
                        let mut sol = vec![None; ms.generics.len()];
                        if let Some(st) = ms.self_ty {
                            self.prog.match_ty(st, t, &mut sol);
                        }
                        let recv = [Ty::Ref(false, intern(t)), fref];
                        fid = self.resolve_call(m, &recv, sol, None, span)?.0;
                    }
                    let fs = self.insts.lock().unwrap().sig(self.prog, fid).clone();
                    let fr = self.fref(fid, &fs);
                    let mut cv = vec![];
                    if is_sret(&fs) {
                        cv.push(self.temp(fs.ret));
                    }
                    cv.push(x);
                    cv.push(f);
                    self.call_abi(fr, &fs, &cv);
                    if is_sret(&fs) && self.prog.index.contains_key("__exr_fmt_status") {
                        self.call_named("__exr_fmt_status", vec![Ty::Unit], &[(f, fref), (cv[0], fs.ret)], SP)?;
                    }
                } else if debug {
                    self.fmt_derived(sid, x, f)?;
                } else {
                    return Err(format!("`{bname}` doesn't implement `Display`"));
                }
            }
            t => return Err(format!("`{}` cannot be formatted", self.prog.tn(t))),
        }
        self.b.ins().return_(&[]);
        Ok(())
    }

    /// `[a, b, ..]`
    pub(crate) fn fmt_list(&mut self, f: Value, p: Value, n: Value, e: Ty, me: &str) -> R<()> {
        let fty = self.formatter_ty()?;
        let fref = Ty::Ref(true, intern(fty));
        let span = SP;
        let str_ref = Ty::Ref(false, intern(Ty::Str));
        let empty = self.str_const("");
        let kind = self.b.ins().iconst(types::I8, 2);
        self.call_named("__exr_dbg_begin", vec![Ty::Unit], &[(f, fref), (empty, str_ref), (kind, Ty::U8)], span)?;
        let (es, _) = self.prog.size_align(e);
        let i = self.b.declare_var(types::I64);
        let z = self.b.ins().iconst(types::I64, 0);
        self.b.def_var(i, z);
        let head = self.b.create_block();
        let body = self.b.create_block();
        let done = self.b.create_block();
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(head);
        let iv = self.b.use_var(i);
        let more = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, n);
        self.b.ins().brif(more, body, &[], done, &[]);
        self.b.switch_to_block(body);
        let iv = self.b.use_var(i);
        let empty = self.str_const("");
        self.call_named("__exr_dbg_item", vec![Ty::Unit], &[(f, fref), (iv, Ty::Usize), (empty, str_ref)], span)?;
        let off = self.b.ins().imul_imm_s(iv, es as i64);
        let a = self.b.ins().iadd(p, off);
        self.call_named(me, vec![e], &[(a, Ty::Ref(false, intern(e))), (f, fref)], span)?;
        self.call_named("__exr_dbg_item_end", vec![Ty::Unit], &[(f, fref)], span)?;
        let iv = self.b.use_var(i);
        let next = self.b.ins().iadd_imm_s(iv, 1);
        self.b.def_var(i, next);
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(done);
        let fl = self.b.ins().iconst(types::I8, 0);
        self.call_named("__exr_dbg_end", vec![Ty::Unit], &[(f, fref), (n, Ty::Usize), (kind, Ty::U8), (fl, Ty::Bool)], span)?;
        Ok(())
    }

    /// `#[derive(Debug)]` structs / enums and tuples
    pub(crate) fn fmt_derived(&mut self, sid: u32, x: Value, f: Value) -> R<()> {
        let fty = self.formatter_ty()?;
        let fref = Ty::Ref(true, intern(fty));
        let span = SP;
        let b = self.prog.base_of(sid);
        let sd = &self.prog.structs[sid as usize];
        let tuple = self.prog.is_tuple(b);
        let bname = self.prog.structs[b as usize].name.clone();
        // (a name inside a module `m__Ty` (a clashing name flattened) is shown with its original name, and so is that of
        // a type of a fn body, `Ty__h<N>` (one per block it is hoisted out of))
        let shown = crate::traits::unhoisted(&bname);
        let bname = match shown.rfind("__") {
            Some(i) if i > 0 && !shown.starts_with('_') => shown[i + 2..].to_string(),
            _ => shown.to_string(),
        };
        // The candidates of (name, fields (name, type, offset), whether named). Per discriminant for an enum
        let shapes: Vec<(Option<i128>, String, Vec<(String, Ty, u32)>, bool)> = if sd.is_enum {
            sd.variants
                .iter()
                .map(|v| {
                    (
                        Some(v.discr),
                        v.name.clone(),
                        v.fields.clone(),
                        v.kind == crate::types::VariantKind::Struct,
                    )
                })
                .collect()
        } else {
            let named = sd.fields.first().is_some_and(|f| f.0.parse::<usize>().is_err());
            vec![(None, if tuple { String::new() } else { bname }, sd.fields.clone(), named)]
        };
        let tag = if sd.is_enum {
            Some(self.load_tag(x, 0, sid))
        } else {
            None
        };
        let done = self.b.create_block();
        for (discr, name, fields, named) in shapes {
            let next = self.b.create_block();
            if let (Some(d), Some(tag)) = (discr, tag) {
                let yes = self.b.create_block();
                let c = self.tag_eq(tag, d);
                self.b.ins().brif(c, yes, &[], next, &[]);
                self.b.switch_to_block(yes);
            }
            // (a name the compiler renamed prints as it was: `__u_Iter` / `__p_ThreadId`, prelude::unrenamed; a variant
            // the program itself names `__p_Ready` prints as `__p_Ready`)
            let nm = self.str_const(crate::prelude::unrenamed(&name));
            let str_ref = Ty::Ref(false, intern(Ty::Str));
            if fields.is_empty() && !tuple {
                self.call_named("__exr_fmt_lit", vec![Ty::Unit], &[(f, fref), (nm, str_ref)], span)?;
            } else {
                let kind = self.b.ins().iconst(types::I8, if named { 0 } else { 1 });
                self.call_named("__exr_dbg_begin", vec![Ty::Unit], &[(f, fref), (nm, str_ref), (kind, Ty::U8)], span)?;
                for (i, (fname, ft, off)) in fields.iter().enumerate() {
                    let iv = self.b.ins().iconst(types::I64, i as i64);
                    // (a raw field's name without its `r#`, as rustc's derive prints it: `HasKeywordField { struct: 3 }`)
                    let key = self.str_const(if named { fname.strip_prefix("r#").unwrap_or(fname) } else { "" });
                    self.call_named("__exr_dbg_item", vec![Ty::Unit], &[(f, fref), (iv, Ty::Usize), (key, str_ref)], span)?;
                    let a = self.addr_plus(x, *off as i32);
                    self.call_named("__exr_debug", vec![*ft], &[(a, Ty::Ref(false, intern(*ft))), (f, fref)], span)?;
                    self.call_named("__exr_dbg_item_end", vec![Ty::Unit], &[(f, fref)], span)?;
                }
                let n = self.b.ins().iconst(types::I64, fields.len() as i64);
                let tf = self.b.ins().iconst(types::I8, tuple as i64);
                self.call_named("__exr_dbg_end", vec![Ty::Unit], &[(f, fref), (n, Ty::Usize), (kind, Ty::U8), (tf, Ty::Bool)], span)?;
            }
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(next);
            if discr.is_none() {
                self.b.ins().jump(done, &[]);
                let dead = self.b.create_block();
                self.b.switch_to_block(dead);
            }
        }
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
        Ok(())
    }
}

impl Cx<'_> {
    /// The body of `__exr_hash::<T>(x: &T) -> u64` (integers are mixed by multiplication, strings with FNV over their bytes,
    /// struct / enum / tuple / array combine the hashes of their elements)
    pub(crate) fn hash_glue_body(&mut self, sig: &FnSig) -> R<()> {
        let entry = self.b.create_block();
        self.b.switch_to_block(entry);
        self.b.seal_block(entry);
        let x = self.entry_params(sig)[0];
        let Some(Ty::Ref(_, t)) = sig.params.first() else {
            return Err("internal: bad hash glue signature".into());
        };
        let h = self.hash_at(x, **t)?;
        self.b.ins().return_(&[h]);
        Ok(())
    }

    pub(crate) fn mix(&mut self, h: Value, v: Value) -> Value {
        let a = self.b.ins().imul_imm_s(h, 31);
        let s = self.b.ins().iadd(a, v);
        let m = self.b.ins().imul_imm_s(s, 0x9E3779B97F4A7C15u64 as i64);
        let sh = self.b.ins().ushr_imm_u(m, 29);
        self.b.ins().bxor(m, sh)
    }

    pub(crate) fn hash_call(&mut self, a: Value, t: Ty) -> R<Value> {
        let span = SP;
        let (v, _) = self.call_named("__exr_hash", vec![t], &[(a, Ty::Ref(false, intern(t)))], span)?;
        Ok(v.unwrap())
    }

    /// The hash of n elements of type et from p: by the length and the elements, a Vec's and a slice's alike
    pub(crate) fn hash_seq(&mut self, p: Value, n: Value, et: Ty) -> R<Value> {
        let (es, _) = self.prog.size_align(et);
        let z = self.b.ins().iconst(types::I64, 0);
        let h0 = self.mix(z, n);
        let (i, h) = (self.b.declare_var(types::I64), self.b.declare_var(types::I64));
        self.b.def_var(i, z);
        self.b.def_var(h, h0);
        let (head, body, done) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(head);
        let iv = self.b.use_var(i);
        let more = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, n);
        self.b.ins().brif(more, body, &[], done, &[]);
        self.b.switch_to_block(body);
        let off = self.b.ins().imul_imm_s(iv, es as i64);
        let a = self.b.ins().iadd(p, off);
        let v = self.hash_call(a, et)?;
        let hv = self.b.use_var(h);
        let h2 = self.mix(hv, v);
        self.b.def_var(h, h2);
        let i2 = self.b.ins().iadd_imm_s(iv, 1);
        self.b.def_var(i, i2);
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(done);
        Ok(self.b.use_var(h))
    }

    /// The trailing slice or str of a one-field DST shares its fat pointer.
    pub(crate) fn unsized_newtype_field(&self, sid: u32) -> Option<Ty> {
        if let [(_, ty @ (Ty::Str | Ty::Slice(_)), 0)] = self.prog.structs[sid as usize].fields.as_slice() {
            return Some(*ty);
        }
        None
    }

    pub(crate) fn hash_at(&mut self, x: Value, t: Ty) -> R<Value> {
        let span = SP;
        let u8s = Ty::Ref(false, intern(Ty::Slice(intern(Ty::U8))));
        Ok(match t {
            Ty::Unit | Ty::Never => self.b.ins().iconst(types::I64, 0),
            t if t.is_int() || matches!(t, Ty::Bool | Ty::Char) => {
                let ct = clif_ty(t).unwrap();
                let v = self.load_scalar(t, ct, x, 0);
                let z = self.b.ins().iconst(types::I64, 0);
                if ct == types::I128 {
                    let (lo, hi) = self.b.ins().isplit(v);
                    let h = self.mix(z, lo);
                    self.mix(h, hi)
                } else {
                    let v = if ct == types::I64 { v } else { self.b.ins().uextend(types::I64, v) };
                    self.mix(z, v)
                }
            }
            Ty::Str | Ty::Ref(_, Ty::Str) | Ty::Box(Ty::Str) => {
                self.call_named("__exr_hash_bytes", vec![Ty::Unit], &[(x, u8s)], span)?.0.unwrap()
            }
            Ty::Ref(_, i) | Ty::Box(i) if i.is_dst_struct() => self.hash_at(x, *i)?,
            Ty::Ref(_, i) | Ty::Box(i) if !t.is_fat() => {
                let p = self.load_pointer_word(x, 0);
                self.hash_call(p, *i)?
            }
            // (`&[T]` / `Box<[T]>`: by its length and elements, as a Vec's)
            Ty::Ref(_, Ty::Slice(e)) | Ty::Box(Ty::Slice(e)) => {
                let p = self.load_pointer_word(x, 0);
                let n = self.load_fat_metadata(x, 0);
                self.hash_seq(p, n, **e)?
            }
            // (the prelude's Rc / Arc by their values, as std's: the pointer field is laid out as a `&T`)
            Ty::Struct(sid) if self.prog.is_prelude_rc(self.prog.base_of(sid)) => {
                let inner = self.prog.structs[sid as usize].args.first().copied().unwrap_or(Ty::Unit);
                return self.hash_at(x, Ty::Ref(false, intern(inner)));
            }
            Ty::Array(e, n) => {
                let (es, _) = self.prog.size_align(*e);
                let mut h = self.b.ins().iconst(types::I64, 0);
                for i in 0..n {
                    let a = self.addr_plus(x, (i * es) as i32);
                    let v = self.hash_call(a, *e)?;
                    h = self.mix(h, v);
                }
                h
            }
            Ty::Struct(sid) => {
                if self.prog.index.contains_key("__exr_hash_with_trait")
                    && self.prog.trait_fn_for("Hash", "hash", t).is_some_and(|id| {
                        self.prog.item_of[id as usize].is_some_and(|item| item < self.prog.prelude_from)
                            && self.prog.sigs[id as usize].has_body
                    })
                {
                    let reference = Ty::Ref(false, intern(t));
                    return Ok(self.call_named("__exr_hash_with_trait", vec![t], &[(x, reference)], span)?.0.unwrap());
                }
                if t.is_dst_struct() && let Some(field) = self.unsized_newtype_field(sid) {
                    return self.hash_at(x, Ty::Ref(false, intern(field)));
                }
                let sd = &self.prog.structs[sid as usize];
                let bname = self.prog.structs[self.prog.base_of(sid) as usize].name.clone();
                // A String by its bytes
                if bname == "String" {
                    let (fat, _) = self
                        .deref_to_slice(x, sid, false)
                        .ok_or("internal: bad String")?;
                    return Ok(self.call_named("__exr_hash_bytes", vec![Ty::Unit], &[(fat, u8s)], span)?.0.unwrap());
                }
                // A `Cow<str>` by its text, as it compares (Owned or Borrowed), the same as a String's hash
                if bname == "__CowStr" && self.prog.index.contains_key("__cow_str_hash") {
                    return Ok(self.call_named("__cow_str_hash", vec![], &[(x, Ty::Ref(false, intern(t)))], span)?.0.unwrap());
                }
                // (and a `Cow<[T]>` by its slice: an Owned key is found by a Borrowed one)
                if bname == "Cow" && self.prog.is_prelude_struct(sid) && let Some((fat, slice)) = self.deref_to_slice(x, sid, false) {
                    return self.hash_at(fat, slice);
                }
                // A VecDeque by its elements in order, not by its ring buffer's address and head
                if bname == "VecDeque" && self.prog.index.contains_key("__vecdeque_hash") && self.prog.is_prelude_struct(sid) {
                    let element = self.prog.structs[sid as usize].args.first().copied().unwrap_or(Ty::Unit);
                    return Ok(self.call_named("__vecdeque_hash", vec![element], &[(x, Ty::Ref(false, intern(t)))], span)?.0.unwrap());
                }
                // A Vec by its length and elements (not by the buffer's address)
                if let Some((po, lo, et)) = self.vec_fields(sid) {
                    let p = self.load_pointer_word(x, po as i32);
                    let n = self.load_pointer_word(x, lo as i32);
                    return self.hash_seq(p, n, et);
                }
                let is_enum = sd.is_enum;
                let tag_ty = sd.tag;
                let fields = sd.fields.clone();
                let variants: Vec<(i128, Vec<(String, Ty, u32)>)> =
                    sd.variants.iter().map(|v| (v.discr, v.fields.clone())).collect();
                if is_enum {
                    let tag = self.load_tag(x, 0, sid);
                    let t64 = if clif_ty(tag_ty) == Some(types::I64) {
                        tag
                    } else {
                        self.b.ins().uextend(types::I64, tag)
                    };
                    let z = self.b.ins().iconst(types::I64, 0);
                    let h0 = self.mix(z, t64);
                    let done = self.b.create_block();
                    let res = self.b.append_block_param(done, types::I64);
                    for (d, fs) in variants {
                        let yes = self.b.create_block();
                        let next = self.b.create_block();
                        let c = self.tag_eq(tag, d);
                        self.b.ins().brif(c, yes, &[], next, &[]);
                        self.b.switch_to_block(yes);
                        let mut h = h0;
                        for (_, ft, off) in fs {
                            let a = self.addr_plus(x, off as i32);
                            let v = self.hash_call(a, ft)?;
                            h = self.mix(h, v);
                        }
                        self.b.ins().jump(done, &[h]);
                        self.b.switch_to_block(next);
                    }
                    self.b.ins().jump(done, &[h0]);
                    self.b.switch_to_block(done);
                    res
                } else {
                    let mut h = self.b.ins().iconst(types::I64, 0);
                    for (_, ft, off) in fields {
                        let a = self.addr_plus(x, off as i32);
                        let v = self.hash_call(a, ft)?;
                        h = self.mix(h, v);
                    }
                    h
                }
            }
            // Raw pointers and fn pointers by address (same as std)
            Ty::Ptr(..) | Ty::Fn(_) => {
                let v = self.load_pointer_word(x, 0);
                let z = self.b.ins().iconst(types::I64, 0);
                self.mix(z, v)
            }
            // (an object by the program's impl for it, `impl Hash for dyn Shape`, as std's `impl<T: ?Sized + Hash> Hash
            // for Box<T>` and `&T`'s hash what they point to; a Box first by the program's impl for the Box itself. x is
            // the address of the (data, vtable) pair, a `&Box<dyn Shape>` and a `&dyn Shape`'s value alike)
            Ty::Ref(_, object @ Ty::Dyn(_)) | Ty::Box(object @ Ty::Dyn(_)) if self.prog.index.contains_key("__exr_hash_with_trait") => {
                let target = if matches!(t, Ty::Box(_)) && self.prog.prim_impls.contains(&(t, "Hash".to_string())) { t } else { *object };
                self.call_named("__exr_hash_with_trait", vec![target], &[(x, Ty::Ref(false, intern(target)))], span)?.0.unwrap()
            }
            t => return Err(format!("`{}` cannot be used as a hash key", self.prog.tn(t))),
        })
    }
}

// --- Ordering comparison (PartialOrd / Ord) ---------------------------------------------

impl Cx<'_> {
    /// Turns a value v (of type t) into an (address, pointee type) that can be passed to the comparison glue.
    /// Thin references are followed to their pointee, and scalar values are put in a temporary slot
    pub(crate) fn ord_addr(&mut self, v: Value, t: Ty) -> (Value, Ty) {
        let (mut v, mut t) = (v, t);
        loop {
            match t {
                Ty::Ref(_, i) if !t.is_fat() => {
                    if matches!(i, Ty::Ref(..)) && !i.is_fat() {
                        v = self.load_pointer_word(v, 0);
                        t = *i;
                        continue;
                    }
                    return (v, *i);
                }
                t if t.is_agg() || t.is_fat() => return (v, t),
                t => {
                    let a = self.temp(t);
                    self.b.ins().store(mf(), v, a, 0);
                    return (a, t);
                }
            }
        }
    }

    /// `__exr_cmp::<t>(a, b)` (a, b are addresses of values of t) → an i32 of -1 / 0 / 1
    pub(crate) fn cmp_call(&mut self, a: Value, b: Value, t: Ty) -> R<Value> {
        if t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Unit | Ty::Never | Ty::Ptr(..)) {
            return self.cmp_at(a, b, t);
        }
        // If there is no glue, expand it in place
        if !self.prog.index.contains_key("__exr_cmp") {
            if self.cmp_depth > 16 {
                return Err(format!("comparison of the recursive type `{}` is not supported", self.prog.tn(t)));
            }
            self.cmp_depth += 1;
            let r = self.cmp_at(a, b, t);
            self.cmp_depth -= 1;
            return r;
        }
        let span = SP;
        let r = Ty::Ref(false, intern(t));
        let (v, _) = self.call_named("__exr_cmp", vec![t], &[(a, r), (b, r)], span)?;
        Ok(v.unwrap())
    }

    /// The body of `__exr_cmp::<T>(a: &T, b: &T) -> i32`
    pub(crate) fn cmp_glue_body(&mut self, sig: &FnSig) -> R<()> {
        let entry = self.b.create_block();
        self.b.switch_to_block(entry);
        self.b.seal_block(entry);
        let ps = self.entry_params(sig);
        let (a, b) = (ps[0], ps[1]);
        let Some(Ty::Ref(_, t)) = sig.params.first() else {
            return Err("internal: bad cmp glue signature".into());
        };
        let c = self.cmp_at(a, b, **t)?;
        self.b.ins().return_(&[c]);
        Ok(())
    }

    /// The body of `__exr_eq::<T>(a: &T, b: &T) -> bool`
    pub(crate) fn eq_glue_body(&mut self, sig: &FnSig) -> R<()> {
        let entry = self.b.create_block();
        self.b.switch_to_block(entry);
        self.b.seal_block(entry);
        let ps = self.entry_params(sig);
        let (a, b) = (ps[0], ps[1]);
        let Some(Ty::Ref(_, t)) = sig.params.first() else {
            return Err("internal: bad eq glue signature".into());
        };
        let span = SP;
        let c = self.agg_or_scalar_eq(a, b, **t, span)?;
        self.b.ins().return_(&[c]);
        Ok(())
    }

    /// The ordering of 2 scalars (x > y) - (x < y)
    pub(crate) fn cmp_scalar(&mut self, x: Value, y: Value, signed: bool) -> Value {
        let (lt, gt) = if signed {
            (IntCC::SignedLessThan, IntCC::SignedGreaterThan)
        } else {
            (IntCC::UnsignedLessThan, IntCC::UnsignedGreaterThan)
        };
        let l = self.b.ins().icmp(lt, x, y);
        let g = self.b.ins().icmp(gt, x, y);
        let l = self.b.ins().uextend(types::I32, l);
        let g = self.b.ins().uextend(types::I32, g);
        self.b.ins().isub(g, l)
    }

    /// If nonzero, go to done (with that value); if 0, go on to the next block
    pub(crate) fn cmp_chain(&mut self, c: Value, done: Block) {
        let next = self.b.create_block();
        self.b.ins().brif(c, done, &[c], next, &[]);
        self.b.switch_to_block(next);
    }

    /// Compares the sequences (pa, la) and (pb, lb) of element type e lexicographically
    pub(crate) fn cmp_seq(&mut self, pa: Value, la: Value, pb: Value, lb: Value, e: Ty) -> R<Value> {
        let (es, _) = self.prog.size_align(e);
        let done = self.b.create_block();
        let res = self.b.append_block_param(done, types::I32);
        let head = self.b.create_block();
        let body = self.b.create_block();
        let tail = self.b.create_block();
        let i = self.b.declare_var(types::I64);
        let z = self.b.ins().iconst(types::I64, 0);
        self.b.def_var(i, z);
        let n = self.b.ins().umin(la, lb);
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(head);
        let iv = self.b.use_var(i);
        let more = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, n);
        self.b.ins().brif(more, body, &[], tail, &[]);
        self.b.switch_to_block(body);
        let off = self.b.ins().imul_imm_s(iv, es as i64);
        let xa = self.b.ins().iadd(pa, off);
        let xb = self.b.ins().iadd(pb, off);
        let c = self.cmp_call(xa, xb, e)?;
        let nx = self.b.ins().iadd_imm_s(iv, 1);
        self.b.def_var(i, nx);
        self.b.ins().brif(c, done, &[c], head, &[]);
        self.b.switch_to_block(tail);
        let c = self.cmp_scalar(la, lb, false);
        self.b.ins().jump(done, &[c]);
        self.b.switch_to_block(done);
        Ok(res)
    }

    /// keep_to_std of the comparison in `__exr_pord_code::<()>(&__exr_ca.partial_cmp(__exr_cb))`
    pub(crate) fn keep_comparison_to_std(&mut self, e: &Expr, t: Ty) {
        if let Expr::Call(_, args) = e && let [Expr::Ref(_, call)] = args.as_slice() {
            self.keep_to_std(call, t);
        }
    }

    /// The ordering of a, b (addresses of values of t). Like derive(PartialOrd), compares fields / elements lexicographically from the front.
    /// If there is a hand-written partial_cmp / cmp, calls it
    pub(crate) fn cmp_at(&mut self, a: Value, b: Value, t: Ty) -> R<Value> {
        Ok(match t {
            // (`!` too: a value that is never there)
            Ty::Unit | Ty::Never => self.b.ins().iconst(types::I32, 0),
            // (what `where Self: PartialOrd` orders in the fn's own body)
            Ty::Struct(_) if self.user_code && self.prog.given_by_clause(t, "PartialOrd") => self.b.ins().iconst(types::I32, 0),
            // (a fat raw pointer by its address, then its metadata, as core's: `*const [u8]`s from one start order by
            // their lengths, `*const dyn Tr`s by their vtables)
            Ty::Ptr(..) if t.is_fat() => {
                let x = self.load_pointer_word(a, 0);
                let y = self.load_pointer_word(b, 0);
                let by_address = self.cmp_scalar(x, y, false);
                let xm = self.load_fat_metadata(a, 0);
                let ym = self.load_fat_metadata(b, 0);
                let by_metadata = self.cmp_scalar(xm, ym, false);
                let same = self.b.ins().icmp_imm(IntCC::Equal, by_address, 0);
                self.b.ins().select(same, by_metadata, by_address)
            }
            // (raw pointers and fn pointers by their address)
            t if t.is_int() || matches!(t, Ty::Bool | Ty::Char | Ty::Ptr(..) | Ty::Fn(_)) => {
                let ct = clif_ty(t).unwrap();
                let x = self.load_scalar(t, ct, a, 0);
                let y = self.load_scalar(t, ct, b, 0);
                self.cmp_scalar(x, y, t.signed())
            }
            // (NaN: 2, partial_cmp's None; `<` / `>=` and the others are all false for it)
            t if t.is_float() => {
                let ct = clif_ty(t).unwrap();
                let x = self.b.ins().load(ct, mf(), a, 0);
                let y = self.b.ins().load(ct, mf(), b, 0);
                let l = self.b.ins().fcmp(FloatCC::LessThan, x, y);
                let g = self.b.ins().fcmp(FloatCC::GreaterThan, x, y);
                let l = self.b.ins().uextend(types::I32, l);
                let g = self.b.ins().uextend(types::I32, g);
                let c = self.b.ins().isub(g, l);
                let uno = self.b.ins().fcmp(FloatCC::Unordered, x, y);
                let two = self.b.ins().iconst(types::I32, 2);
                self.b.ins().select(uno, two, c)
            }
            Ty::Ref(_, Ty::Str | Ty::Slice(_)) | Ty::Box(Ty::Str | Ty::Slice(_)) => {
                let e = match t {
                    Ty::Ref(_, Ty::Slice(e)) | Ty::Box(Ty::Slice(e)) => **e,
                    _ => Ty::U8,
                };
                let pa = self.load_pointer_word(a, 0);
                let la = self.load_fat_metadata(a, 0);
                let pb = self.load_pointer_word(b, 0);
                let lb = self.load_fat_metadata(b, 0);
                self.cmp_seq(pa, la, pb, lb, e)?
            }
            Ty::Ref(_, i) | Ty::Box(i) if i.is_dst_struct() => self.cmp_at(a, b, *i)?,
            Ty::Ref(_, i) | Ty::Box(i) if !t.is_fat() => {
                let pa = self.load_pointer_word(a, 0);
                let pb = self.load_pointer_word(b, 0);
                self.cmp_call(pa, pb, *i)?
            }
            Ty::Array(e, n) => {
                let l = self.b.ins().iconst(types::I64, n as i64);
                self.cmp_seq(a, l, b, l, *e)?
            }
            // (the prelude's Rc / Arc by their values: the pointer field is laid out as a `&T`)
            Ty::Struct(sid) if self.prog.is_prelude_rc(self.prog.base_of(sid)) => {
                let inner = self.prog.structs[sid as usize].args.first().copied().unwrap_or(Ty::Unit);
                self.cmp_at(a, b, Ty::Ref(false, intern(inner)))?
            }
            Ty::Struct(sid) => {
                // (a `Cow<str>` by its text, as it compares and hashes, Owned or Borrowed)
                if self.prog.structs[self.prog.base_of(sid) as usize].name == "__CowStr" && self.prog.index.contains_key("__cow_str_cmp") {
                    let r = Ty::Ref(false, intern(t));
                    return Ok(self.call_named("__cow_str_cmp", vec![], &[(a, r), (b, r)], SP)?.0.unwrap());
                }
                // (a VecDeque by its elements in order, a BTreeMap by its entries, each key and then its value)
                let helper = match self.prog.structs[self.prog.base_of(sid) as usize].name.as_str() {
                    "VecDeque" => "__vecdeque_cmp",
                    "BTreeMap" => "__btreemap_cmp",
                    _ => "",
                };
                if !helper.is_empty() && self.prog.index.contains_key(helper) && self.prog.is_prelude_struct(sid) {
                    let r = Ty::Ref(false, intern(t));
                    let args = self.prog.structs[sid as usize].args.clone();
                    return Ok(self.call_named(helper, args, &[(a, r), (b, r)], SP)?.0.unwrap());
                }
                // Vec / String by their sequence of contents
                if let Some((fa, ft)) = self.deref_to_slice(a, sid, false) {
                    let (fb, _) = self.deref_to_slice(b, sid, false).unwrap();
                    return self.cmp_at(fa, fb, ft);
                }
                let user = ["partial_cmp", "cmp"]
                    .into_iter()
                    .find(|m| !self.prog.is_tuple(sid) && self.prog.std_method(sid, m).is_some_and(|id| self.prog.sigs[id as usize].has_self));
                if let Some(m) = user {
                    // A hand-written impl: `__exr_pord_i32(&__a.partial_cmp(__b))`
                    let r = Ty::Ref(false, intern(t));
                    self.scopes.push(vec![]);
                    self.bind("__exr_ca".into(), r, Some(a));
                    self.bind("__exr_cb".into(), r, Some(b));
                    let src = if m == "partial_cmp" && self.prog.index.contains_key("__exr_pord_code") {
                        "__exr_pord_code::<()>(&__exr_ca.partial_cmp(__exr_cb))"
                    } else if m == "partial_cmp" {
                        "__exr_pord_i32::<()>(&__exr_ca.partial_cmp(__exr_cb))"
                    } else {
                        "__exr_ord_i32::<()>(&__exr_ca.cmp(__exr_cb))"
                    };
                    let e = crate::parse::parse_expr(src)?;
                    let e = self.keep_expr(e);
                    self.keep_comparison_to_std(e, t);
                    let (v, _) = self.expr(e, Some(Ty::I32))?;
                    self.scopes.pop();
                    return Ok(v.unwrap());
                }
                if t.is_dst_struct() && let Some(field) = self.unsized_newtype_field(sid) {
                    return self.cmp_at(a, b, Ty::Ref(false, intern(field)));
                }
                let sd = &self.prog.structs[sid as usize];
                let is_enum = sd.is_enum;
                let tag_ty = sd.tag;
                let fields = sd.fields.clone();
                let variants: Vec<(i128, Vec<(String, Ty, u32)>)> =
                    sd.variants.iter().map(|v| (v.discr, v.fields.clone())).collect();
                let done = self.b.create_block();
                let res = self.b.append_block_param(done, types::I32);
                if is_enum {
                    // By the order of the variants' discriminants; for the same variant, lexicographically by fields
                    let ta = self.load_tag(a, 0, sid);
                    let tb = self.load_tag(b, 0, sid);
                    let c = self.cmp_scalar(ta, tb, tag_ty.signed());
                    self.cmp_chain(c, done);
                    for (d, fs) in variants {
                        if fs.is_empty() {
                            continue;
                        }
                        let yes = self.b.create_block();
                        let next = self.b.create_block();
                        let is_v = self.tag_eq(ta, d);
                        self.b.ins().brif(is_v, yes, &[], next, &[]);
                        self.b.switch_to_block(yes);
                        for (_, ft, off) in fs {
                            let (fa, fb) = (self.addr_plus(a, off as i32), self.addr_plus(b, off as i32));
                            let c = self.cmp_call(fa, fb, ft)?;
                            self.cmp_chain(c, done);
                        }
                        let z = self.b.ins().iconst(types::I32, 0);
                        self.b.ins().jump(done, &[z]);
                        self.b.switch_to_block(next);
                    }
                } else {
                    for (_, ft, off) in fields {
                        let (fa, fb) = (self.addr_plus(a, off as i32), self.addr_plus(b, off as i32));
                        let c = self.cmp_call(fa, fb, ft)?;
                        self.cmp_chain(c, done);
                    }
                }
                let z = self.b.ins().iconst(types::I32, 0);
                self.b.ins().jump(done, &[z]);
                self.b.switch_to_block(done);
                res
            }
            t => return Err(format!("`{}` cannot be compared with `<`", self.prog.tn(t))),
        })
    }

    /// `a.cmp(&b)` / `a.partial_cmp(&b)` (types with no hand-written impl: integers, tuples, derived types, etc.)
    pub(crate) fn ord_method(&mut self, mc: &Expr) -> R<Option<V>> {
        let Expr::MethodCall(receiver, method, _, margs, span) = mc else { return Ok(None) };
        let name = method.to_string();
        if !matches!(name.as_str(), "cmp" | "partial_cmp") || margs.len() != 1 {
            return Ok(None);
        }
        let (helper, trait_name) = if name == "cmp" { ("__exr_cmp_m", "Ord") } else { ("__exr_pcmp_m", "PartialOrd") };
        if !self.prog.index.contains_key(helper) {
            return Ok(None);
        }
        // (a call that names std's trait, `PartialOrd::partial_cmp(a, b)`: its impl's method, not one of the type's own nor
        // another trait's of the name)
        let of_std = self.explicit_trait.as_ref().is_some_and(|(_, tr)| tr == trait_name);
        let written = |prog: &Program, sid: u32| {
            if of_std { prog.std_method(sid, &name).filter(|&id| prog.may_be_std_method(id, &name)) } else { prog.self_method(sid, &name) }
        };
        // If there is a hand-written cmp, an ordinary method call
        if let Some(mut t) = self.peek(&**receiver) {
            while let Ty::Ref(_, i) = t {
                t = *i;
            }
            // (an object's, `b.partial_cmp(&Foo)` of a `b: &dyn B` with `trait B: PartialOrd<Foo>`: through its table)
            if let Ty::Dyn(_) = t {
                return Ok(None);
            }
            if let Ty::Struct(sid) = t {
                if written(self.prog, sid).is_some() {
                    return Ok(None);
                }
                let iterator_cmp = self.prog.self_default_method(sid, &name)
                    .is_some_and(|id| self.prog.sigs[id as usize].trait_of.as_deref() == Some("Iterator"));
                if iterator_cmp && self.explicit_trait.as_ref().is_none_or(|(_, tr)| tr == "Iterator") {
                    return Ok(None);
                }
            }
        }
        // (a Deref struct's that lacks the trait: its target's, through the ordinary lookup)
        if self.explicit_trait.is_none() && self.peek(&**receiver).is_some_and(|t| self.deref_lacks_cmp(t, &name, trait_name)) {
            return Ok(None);
        }
        // (E0599: a receiver that surely lacks the trait, `P` with no PartialOrd or `P<N>` of a derived one with an N
        // that has none)
        if self.explicit_trait.is_none()
            && let Some(t) = self.peek(&**receiver)
            && let Some(m) = self.unmet_cmp_method(t, &name, trait_name)
        {
            return Err(self.at(span.at, m));
        }
        let (v, t) = self.operand(&**receiver, None, true)?;
        let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
        let (ra, rt) = self.ord_addr(v, t);
        // (`Abs(-3).cmp(&b)`: a hand-written impl found only once the receiver's type is known after evaluation calls that method with the evaluated value)
        if let Ty::Struct(sid) = rt {
            if let Some(id) = written(self.prog, sid) {
                let args: Vec<&Expr> = margs.iter().collect();
                return self.call_fn(id, Some((ra, Ty::Ref(false, intern(rt)))), &args, None, None, SP).map(Some);
            }
            if self.env_rigid && self.prog.is_placeholder(sid)
                && !self.prog.tdb.user.contains(trait_name)
                && self.prog.tdb.placeholder_lacks(self.prog, rt, trait_name)
                && self.prog.fns_named(&name).into_iter().flatten().all(|&id| {
                    self.prog.sigs[id as usize].trait_of.as_deref().is_none_or(|tr| !self.prog.tdb.user.contains(tr))
                })
            {
                return Err(self.at(span.at, format!("no method named `{name}` found for type parameter `{}` in the current scope {}", self.prog.tn(rt), super::RIGID_METHOD_BOUND)));
            }
        }
        let arg = &margs[0];
        let r = Ty::Ref(false, intern(rt));
        // A slice or str value already carries its reference. Coerce an
        // argument to that reference before passing its address to the glue.
        let want = match t {
            Ty::Ref(_, target @ (Ty::Slice(_) | Ty::Str)) => Ty::Ref(false, target),
            _ => r,
        };
        let (av, at) = self.operand(arg, Some(want), true)?;
        let Some(av) = av else { return Ok(Some((None, Ty::Never))) };
        let (aa, at2) = self.ord_addr(av, at);
        // (a type parameter against what its bound names, `x.partial_cmp(&y)` with `T: PartialOrd<U>`)
        let by_bound = || {
            name == "partial_cmp"
                && self.env_rigid
                && match rt {
                    Ty::Struct(s) if let Some(bounds) = self.prog.structs[s as usize].placeholder.as_deref() => {
                        self.placeholder_order_rhs(bounds, Some(at2)).is_some()
                    }
                    _ => self.ph_cmp_bound(rt, at2, trait_name),
                }
        };
        if !matches!(at, Ty::Ref(..)) || at2 != rt && !by_bound() {
            return err(
                SP,
                format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(want), self.prog.tn(at)),
            );
        }
        // (a floating-point partial_cmp is None on NaN)
        if name == "partial_cmp" && rt.is_float() && self.prog.index.contains_key("__exr_pcmp_fl") {
            let ct = clif_ty(rt).unwrap();
            let x = self.b.ins().load(ct, mf(), ra, 0);
            let y = self.b.ins().load(ct, mf(), aa, 0);
            return self.call_named("__exr_pcmp_fl", vec![rt], &[(x, rt), (y, rt)], SP).map(Some);
        }
        self.call_named(helper, vec![rt], &[(ra, r), (aa, r)], SP).map(Some)
    }
}


/// The trait object type `s` (`Display`, `fmt::Debug + Send` ..) has the formatting trait's `fmt`
impl Cx<'_> {
    /// The number type of std's NonZero type t (a prelude struct whose one field is that number), if t is one
    pub(crate) fn nonzero_inner(&self, t: Ty) -> Option<Ty> {
        let Ty::Struct(sid) = t else { return None };
        let b = self.prog.base_of(sid);
        if !self.prog.struct_item.get(b as usize).is_some_and(|&i| i >= self.prog.prelude_from) {
            return None;
        }
        let [inner] = self.prog.structs[sid as usize].args.as_slice() else { return None };
        (matches!(self.prog.structs[b as usize].name.as_str(), "NonZero" | "__p_NonZero") && inner.is_int()).then_some(*inner)
    }
}



/// Where the k-th char of a string literal's value is in its source text `t` (which starts at `start`): escapes,
/// `\` line continuations and raw strings counted; k past the end is the closing quote
pub(crate) fn lit_char_pos(t: &str, start: Sp, k: usize) -> Option<Sp> {
    let cs: Vec<char> = t.chars().collect();
    let (mut line, mut col) = (start.line, start.col);
    let mut i = 0;
    let step = |i: &mut usize, line: &mut u32, col: &mut u32| {
        if cs[*i] == '\n' {
            *line += 1;
            *col = 0;
        } else {
            *col += 1;
        }
        *i += 1;
    };
    // (the prefix: `b` / `c`, then `r` and its `#`s, then the quote)
    while i < cs.len() && matches!(cs[i], 'b' | 'c') {
        step(&mut i, &mut line, &mut col);
    }
    let raw = i < cs.len() && cs[i] == 'r';
    let mut hashes = 0;
    if raw {
        step(&mut i, &mut line, &mut col);
        while i < cs.len() && cs[i] == '#' {
            hashes += 1;
            step(&mut i, &mut line, &mut col);
        }
    }
    if i >= cs.len() || cs[i] != '"' {
        return None;
    }
    step(&mut i, &mut line, &mut col);
    let mut n = 0;
    while i < cs.len() {
        let at = Sp { line, col };
        // (the closing quote)
        if cs[i] == '"' && (!raw || cs[i + 1..].iter().take(hashes).filter(|&&c| c == '#').count() == hashes) {
            return Some(at);
        }
        if !raw && cs[i] == '\\' && i + 1 < cs.len() {
            if cs[i + 1] == '\n' {
                // (a line continuation: the newline and the white space after it are no chars of the value)
                step(&mut i, &mut line, &mut col);
                while i < cs.len() && cs[i].is_whitespace() {
                    step(&mut i, &mut line, &mut col);
                }
                continue;
            }
            if n == k {
                return Some(at);
            }
            let len = match cs[i + 1] {
                'x' => 4,
                'u' => cs[i..].iter().position(|&c| c == '}').map_or(2, |p| p + 1),
                _ => 2,
            };
            for _ in 0..len.min(cs.len() - i) {
                step(&mut i, &mut line, &mut col);
            }
            n += 1;
            continue;
        }
        if n == k {
            return Some(at);
        }
        step(&mut i, &mut line, &mut col);
        n += 1;
    }
    None
}

/// A format argument that changes nothing it is given: a place, `&place` or a literal (fmt_eval_args)
fn fmt_arg_inert(a: &Expr) -> bool {
    match strip_paren(a) {
        Expr::Lit(..) => true,
        Expr::Ref(false, x) => is_place_expr(strip_paren(x)),
        x => is_place_expr(x),
    }
}
