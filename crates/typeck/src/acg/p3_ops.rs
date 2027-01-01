use super::*;
use crate::program::PathTail;
use crate::parse::{Expr, GArg};
use crate::types::{Ty, intern};
use crate::acg::clif::MemFlagsData;

thread_local! {
    /// The types the eq_at calls on the way to this one compare, the outermost first
    static EQ_PATH: std::cell::RefCell<Vec<Ty>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// How many comparisons eq_at writes out one inside the other before it gives up, also when none meets its own type
/// again, before the stack ends (rustc's recursion limit is 128)
const EQ_DEPTH_LIMIT: usize = 1024;

/// `(x)` (the same shape as the parentheses of syn's parse_quote!)
fn paren(e: &Expr) -> Expr {
    Expr::Paren(Box::new(e.clone()))
}

pub(super) fn block_type_keys(block: &crate::parse::Block, keys: &mut Vec<usize>) {
    for stmt in &block.stmts {
        match stmt {
            Stmt::Let(_, _, init, otherwise, _) => {
                keys.push(crate::ast_infer::stmt_key(stmt));
                if let Some(init) = init {
                    expr_type_keys(init, keys);
                }
                if let Some(otherwise) = otherwise {
                    block_type_keys(otherwise, keys);
                }
            }
            Stmt::Expr(expr, _) => expr_type_keys(expr, keys),
            Stmt::Item(_) => {}
        }
    }
}

pub(crate) fn expr_type_keys(expr: &Expr, keys: &mut Vec<usize>) {
    keys.push(expr as *const Expr as usize);
    match expr {
        Expr::Block(_, _, block) | Expr::Const(block) | Expr::Loop(_, block) => block_type_keys(block, keys),
        Expr::If(cond, then_branch, else_branch) => {
            expr_type_keys(cond, keys);
            block_type_keys(then_branch, keys);
            if let Some(else_branch) = else_branch {
                expr_type_keys(else_branch, keys);
            }
        }
        Expr::While(_, head, body) | Expr::For(_, _, head, body) => {
            expr_type_keys(head, keys);
            block_type_keys(body, keys);
        }
        Expr::Closure(_, params, _, body, _) => {
            keys.extend(params.iter().map(|(pattern, _)| pattern as *const Pat as usize));
            expr_type_keys(body, keys);
        }
        _ => crate::ast_closure::each_child_pub(expr, &mut |child| expr_type_keys(child, keys)),
    }
}

/// The method calls written in expr, its blocks and its closures, of the names `named` holds of, by what
/// Program::bound_calls keys them by. None where it has a macro, whose arguments are not in the tree
pub(crate) fn method_calls_in(expr: &Expr, named: &dyn Fn(&str) -> bool) -> Option<Vec<(crate::parse::Pos, u64)>> {
    type Calls = Option<Vec<(crate::parse::Pos, u64)>>;
    fn of_block(block: &crate::parse::Block, named: &dyn Fn(&str) -> bool, calls: &mut Calls) {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let(_, _, init, otherwise, _) => {
                    init.iter().for_each(|init| of_expr(init, named, calls));
                    otherwise.iter().for_each(|otherwise| of_block(otherwise, named, calls));
                }
                Stmt::Expr(expr, _) => of_expr(expr, named, calls),
                Stmt::Item(_) => {}
            }
        }
    }
    fn of_expr(expr: &Expr, named: &dyn Fn(&str) -> bool, calls: &mut Calls) {
        match expr {
            Expr::Macro(..) => *calls = None,
            Expr::MethodCall(_, name, _, _, sp) if named(name) => {
                if let Some(calls) = calls {
                    calls.push((sp.at, crate::ast_infer::expr_hash(expr)));
                }
            }
            _ => {}
        }
        match expr {
            _ if calls.is_none() => {}
            Expr::Block(_, _, block) | Expr::Const(block) | Expr::Loop(_, block) => of_block(block, named, calls),
            Expr::If(cond, then_branch, else_branch) => {
                of_expr(cond, named, calls);
                of_block(then_branch, named, calls);
                else_branch.iter().for_each(|else_branch| of_expr(else_branch, named, calls));
            }
            Expr::While(_, head, body) | Expr::For(_, _, head, body) => {
                of_expr(head, named, calls);
                of_block(body, named, calls);
            }
            Expr::Closure(_, _, _, body, _) => of_expr(body, named, calls),
            _ => crate::ast_closure::each_child_pub(expr, &mut |child| of_expr(child, named, calls)),
        }
    }
    let mut calls = Some(vec![]);
    of_expr(expr, named, &mut calls);
    calls
}

pub(crate) fn copy_types(types: &mut crate::ast_infer::LetTypes, original: Vec<usize>, copied: Vec<usize>) {
    debug_assert_eq!(original.len(), copied.len());
    for (from, to) in original.into_iter().zip(copied) {
        if let Some(&ty) = types.get(&from) {
            types.insert(to, ty);
            // (and what its branches or elements are coerced to: Cx::met)
            if let Some(&met) = types.get(&(from + crate::ast_infer::MET)) {
                types.insert(to + crate::ast_infer::MET, met);
            }
            if let Some(&met) = types.get(&(from + crate::ast_infer::APART)) {
                types.insert(to + crate::ast_infer::APART, met);
            }
        }
    }
}

/// An integer expression whose result can take its type from the surrounding context.
fn unsuffixed_integer_expression(expression: &Expr, depth: u8) -> bool {
    if depth == 0 {
        return false;
    }
    match strip_paren(expression) {
        Expr::Binary(op, left, right, _) if promotable_int_op(op) => {
            unsuffixed_integer_expression(left, depth - 1)
                && (matches!(op.as_str(), "<<" | ">>") || unsuffixed_integer_expression(right, depth - 1))
        }
        Expr::Unary(op, inner, _) if matches!(op.as_str(), "-" | "!") => unsuffixed_integer_expression(inner, depth - 1),
        expression => super::p2_call::is_unsuffixed_int_lit(expression),
    }
}

pub(super) const NON_CONST_REF_EQ: &str = "cannot call non-const comparison operator in constant functions (E0015)";

impl Cx<'_> {
    /// The place an operator's error is reported at: the binary expression's start
    fn op_pos(&self, e: &Expr) -> Sp {
        // (E0369 at the operator, as rustc (`x = ()` then `*y` on the next line); E0368 at the whole `a += b`)
        match e {
            Expr::Binary(_, _, _, sp) => sp.at,
            Expr::AssignOp(_, _, _, sp) => sp.start,
            _ => SP,
        }
    }

    /// E0277 for arithmetic of a float and an unsuffixed integer literal (`x + 100` with `x: f32`), where the literal
    /// `lit` (an operand of `e`) reported a mismatch when read as the float; else the error `m` as it is. rustc points
    /// at the operator
    fn int_float_op(&self, e: &Expr, lit: &Expr, m: String) -> String {
        let (Expr::Binary(op, l, r, sp) | Expr::AssignOp(op, l, r, sp)) = e else { return m };
        let at_lit = matches!(strip_paren(lit), Expr::Lit(t, _) if t.as_ptr() as usize == self.int_as_float);
        if !at_lit || !matches!(op.as_str(), "+" | "-" | "*" | "/" | "%") {
            return m;
        }
        let float = |x: &Expr| self.peek(x).filter(|t| t.is_float()).map(|t| self.prog.tn(t));
        let right = std::ptr::eq(lit, &**r);
        let Some((lt, rt)) = (if right { float(l).map(|t| (t, "{integer}".to_string())) } else { float(r).map(|t| ("{integer}".to_string(), t)) }) else {
            return m;
        };
        let (l, r) = (lt, rt);
        let msg = match (op.as_str(), matches!(e, Expr::AssignOp(..))) {
            ("+", false) => format!("cannot add `{r}` to `{l}`"),
            ("-", false) => format!("cannot subtract `{r}` from `{l}`"),
            ("*", false) => format!("cannot multiply `{l}` by `{r}`"),
            ("/", false) => format!("cannot divide `{l}` by `{r}`"),
            ("%", false) => format!("cannot calculate the remainder of `{l}` divided by `{r}`"),
            ("+", true) => format!("cannot add-assign `{r}` to `{l}`"),
            ("-", true) => format!("cannot subtract-assign `{r}` from `{l}`"),
            ("*", true) => format!("cannot multiply-assign `{l}` by `{r}`"),
            ("/", true) => format!("cannot divide-assign `{l}` by `{r}`"),
            _ => format!("cannot calculate and assign the remainder of `{l}` divided by `{r}`"),
        };
        self.at(sp.at, format!("{msg} (E0277)"))
    }

    /// rustc's E0369 message for `l op r` (a placeholder `T#` shown as `T`, an unsuffixed literal as `{integer}` /
    /// `{float}`, an unknown type as `_`)
    fn cannot_op(&self, op: &str, lt: Ty, right: &Expr) -> String {
        let show = |t: Ty| self.prog.tn(t).replace('#', "").replace("__u_", "");
        let l = show(lt);
        // (a float first: `1E3` passes is_int_lit too)
        let r = if super::p2_call::is_float_lit(right) {
            "{float}".to_string()
        } else if super::p2_call::is_int_lit(right) {
            "{integer}".to_string()
        } else {
            self.peek(right).map_or("_".to_string(), show)
        };
        match op {
            "+" => format!("cannot add `{r}` to `{l}` (E0369)"),
            "-" => format!("cannot subtract `{r}` from `{l}` (E0369)"),
            "*" => format!("cannot multiply `{l}` by `{r}` (E0369)"),
            "/" => format!("cannot divide `{l}` by `{r}` (E0369)"),
            _ => format!("cannot calculate the remainder of `{l}` divided by `{r}` (E0369)"),
        }
    }

    /// sid's type has a method `m` of `self` beside those of the operator's trait tr, an inherent one (`impl S { fn
    /// add(&self, u8) }` beside `impl Add for S`) or another trait's: an operator's desugared call then names its trait
    /// (Program::self_method_at)
    fn method_beside_operator(&self, sid: u32, m: &str, tr: &str) -> bool {
        let key = format!("{}::{m}", self.prog.structs[self.prog.base_of(sid) as usize].name);
        self.prog.overloads.get(&key).is_some_and(|g| {
            g.iter().any(|&c| {
                let sig = &self.prog.sigs[c as usize];
                sig.has_self && sig.impl_trait.as_deref().is_none_or(|t| t.split('<').next().unwrap_or(t).trim() != tr)
            })
        })
    }

    /// Keeps the call that a `for` or std's glue makes of std's method on a receiver of type t to std's trait,
    /// where the type has another method of the name (Program::std_beside_namesake)
    pub(crate) fn keep_to_std(&mut self, call: &Expr, t: Ty) {
        if let Expr::MethodCall(_, name, ..) = call && let Some(tr) = self.prog.std_beside_namesake(t, name) {
            self.explicit_traits.insert(call as *const Expr as usize, tr.to_string());
        }
    }

    pub(crate) fn unary(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::Unary(op, x, _) = e else { unreachable!() };
        let op = op.as_str();
        // `-v` / `!v` (impl Neg / Not): a method call
        if let ("-" | "!", Some(Ty::Struct(sid))) = (op, self.peek(x)) {
            let (m, tr) = if op == "-" { ("neg", "Neg") } else { ("not", "Not") };
            let bound = self.placeholder_method(sid, m).is_some_and(|id| {
                self.prog.names[id as usize].rsplit_once("::").is_some_and(|(owner, _)| owner == tr)
            });
            if bound || self.prog.std_method(sid, m).is_some() {
                let ne = mcall(paren(x), m, vec![]);
                let ne = self.keep_expr(ne);
                // (the operator's trait where another `neg` is a candidate too, as binary ones do)
                if self.method_beside_operator(sid, m, tr) {
                    self.explicit_traits.insert(ne as *const Expr as usize, tr.to_string());
                }
                return self.expr(ne, expected);
            }
        }
        // (`-&v` / `!&v` with `impl Neg for &J`: that impl's, `(&v).__ref_neg()`)
        if let ("-" | "!", Some(Ty::Ref(_, Ty::Struct(sid)))) = (op, self.peek(x)) {
            let m = if op == "-" { "__ref_neg" } else { "__ref_not" };
            if self.prog.method(*sid, m).is_some() {
                let ne = mcall(paren(x), m, vec![]);
                let ne = self.keep_expr(ne);
                return self.expr(ne, expected);
            }
        }
        // A negative literal (`-128i8` / `-2147483648`) becomes a value right here (not a checked negation of MIN)
        if op == "-" {
            if let Expr::Lit(t, _) = strip_paren(x) {
                // (not `-2f32`: digits with a float's suffix are a float, negated below)
                if let Some(Lit::Int(i)) = lit::lit(t).filter(|l| !matches!(l, Lit::Int(i) if matches!(i.suffix(), "f32" | "f64"))) {
                    let lit_e: &Expr = strip_paren(x);
                    let ty = Ty::from_suffix(i.suffix())
                        .or(expected.filter(|t| t.is_int()))
                        .or_else(|| self.lets.get(&(lit_e as *const Expr as usize)).copied().filter(|t| t.is_int()))
                        .or_else(|| self.lets.get(&(e as *const Expr as usize)).copied().filter(|t| t.is_int()))
                        // (a macro's argument read again, `assert_eq!(f(-1, 1), 5i8)`: inference's type by the
                        // expression's shape, as peek reads it for a literal that is not negated)
                        .or_else(|| (!self.texts.types.is_empty()).then(|| self.peek(lit_e)).flatten().filter(|t| t.is_int()))
                        .or_else(|| (!self.texts.types.is_empty()).then(|| self.peek(e)).flatten().filter(|t| t.is_int()))
                        .unwrap_or(Ty::I32);
                    if ty.signed() {
                        if self.user_code && !self.prog.allow_overflowing_literals && !self.lit_fits(ty, i.base10_digits(), true) {
                            return err(SP, format!("literal out of range for `{}`", self.prog.tn(ty)));
                        }
                        if let Ok(n) = i.base10_digits().parse::<u128>() {
                            let value = self.target_integer_literal(ty, (n as i128).wrapping_neg());
                            let v = self.int_const(ty, value);
                            return Ok((Some(v), ty));
                        }
                    }
                }
            }
        }
        let (v, mut t) = self.expr(x, expected)?;
        let Some(mut v) = v else { return Ok((None, t)) };
        // `-&x` / `!&b` (impl Neg for &i32 and so on): reads the number behind the reference
        if let Ty::Ref(_, i) = t {
            if i.is_int() || i.is_float() || *i == Ty::Bool {
                v = self.b.ins().load(clif_ty(*i).unwrap(), mf(), v, 0);
                t = *i;
            }
        }
        match op {
            "-" if t.is_int() && t.signed() => {
                if self.overflow_checks {
                    let min = self.int_const(t, crate::program::prim_assoc_const(t, "MIN").unwrap());
                    let bad = self.b.ins().icmp(IntCC::Equal, v, min);
                    self.ovf_panic(bad, 6, expr_start(e));
                }
                Ok((Some(self.b.ins().ineg(v)), t))
            }
            "-" if t.is_float() => Ok((Some(self.b.ins().fneg(v)), t)),
            "!" if t == Ty::Bool => Ok((Some(self.b.ins().bxor_imm_u(v, 1)), t)),
            "!" if t.is_int() => Ok((Some(self.b.ins().bnot(v)), t)),
            // (a placeholder's, with the operator, which the placeholder instance's check reports if no bound gives it)
            _ if self.prog.is_placeholder_ty(self.strip_refs(t)) => {
                err(SP, format!("cannot apply unary operator `{op}` to type `{}`", self.prog.tn(t)))
            }
            _ => err(SP, format!("unsupported unary operator for `{}`", self.prog.tn(t))),
        }
    }

    /// E0599 of a comparison method of std's (`eq`, `partial_cmp`, `cmp`, ..) called on a receiver of type rt that
    /// surely lacks its trait tr (lacks_cmp): rustc's words for a reference, a tuple, an array, a derived impl whose
    /// bounds an argument does not meet, or a type of the program's with none (whose comparison methods rustc takes for
    /// Iterator's). Marked as the solver's when rt has a placeholder of an instance whose environment is its bounds
    /// alone (env_rigid), and none in any other placeholder instance
    #[cold]
    #[inline(never)]
    pub(crate) fn unmet_cmp_method(&self, rt: Ty, name: &str, tr: &str) -> Option<String> {
        if !self.user_code || self.prog.blanket.contains_key(name) {
            return None;
        }
        if let Some(m) = self.unmet_ptr_cmp(rt, name, tr) {
            return m;
        }
        // (a method of the name the type has otherwise, of an impl or a trait's default, or through a Deref, which
        // rustc's probe goes on to)
        match self.strip_refs(rt) {
            Ty::Dyn(_) => return None,
            Ty::Struct(sid) if self.prog.method(sid, name).is_some() || self.prog.self_default_method(sid, name).is_some()
                || !self.prog.compares_by_args(self.prog.base_of(sid)) && (self.prog.has_deref(sid) || self.prog.has_deref(self.prog.base_of(sid))) => return None,
            _ => {}
        }
        if !self.lacks_cmp(rt, &|| Some(rt), tr, 0) {
            return None;
        }
        let tn = self.prog.tn(rt);
        let exists = |what: &str| format!("the method `{name}` exists for {what} `{tn}`, but its trait bounds were not satisfied");
        let message = match rt {
            // (a slice's comparisons are of its impls for `[T]`, which rustc's probe does not reach from `&[T]`)
            Ty::Ref(..) if matches!(self.strip_refs(rt), Ty::Slice(_)) => format!("no method named `{name}` found for reference `{tn}` in the current scope"),
            Ty::Ref(..) => exists("reference"),
            Ty::Array(..) => exists("array"),
            Ty::Slice(_) => exists("slice"),
            // (a float's `cmp`: Iterator's, which rustc's probe finds for a type with no Ord)
            Ty::F32 | Ty::F64 => format!("`{tn}` is not an iterator"),
            Ty::Struct(sid) => {
                let b = self.prog.base_of(sid);
                let sd = &self.prog.structs[b as usize];
                if self.prog.is_tuple(b) {
                    exists("tuple")
                } else if self.prog.compares_by_args(b) {
                    // (rustc's words: Option's, Result's and Vec's impls are not reported, Reverse's and the B-trees' are)
                    if matches!(sd.name.as_str(), "Reverse" | "BTreeMap" | "BTreeSet") {
                        exists("struct")
                    } else {
                        format!("no method named `{name}` found for {} `{tn}` in the current scope", if sd.is_enum { "enum" } else { "struct" })
                    }
                } else if self.prog.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == tr)) {
                    exists(if sd.is_enum { "enum" } else { "struct" })
                } else if self.prog.is_placeholder(sid) {
                    return None;
                } else if matches!(name, "partial_cmp" | "cmp" | "eq" | "ne" | "lt" | "le" | "gt" | "ge") {
                    // (Iterator's methods of the names, which rustc's probe finds for a type with no impl of the trait)
                    format!("`{tn}` is not an iterator")
                } else {
                    format!("no method named `{name}` found for {} `{tn}` in the current scope", if sd.is_enum { "enum" } else { "struct" })
                }
            }
            _ => return None,
        };
        // (a placeholder's where clauses or a closure's environment may give it the trait: left to the call's lookup)
        if !self.prog.holds_placeholder(rt, 0) {
            Some(format!("{message} (E0599)"))
        } else {
            self.env_rigid.then(|| format!("{message} {RIGID_METHOD_BOUND}"))
        }
    }

    /// A comparison method of std's Box, Rc or Arc (behind references), whose impls ask the target's trait (`impl<T:
    /// ?Sized + Ord> Ord for Rc<T>`): Some(None) when the target surely lacks tr (E0599, as rustc's probe finds the
    /// impl and reports its bound; marked as the solver's when the target holds a placeholder), None for any other
    /// receiver. A float's `max` / `min` / `clamp` are the float's own, through the deref: not asked here
    #[cold]
    #[inline(never)]
    pub(crate) fn unmet_ptr_cmp(&self, rt: Ty, name: &str, tr: &str) -> Option<Option<String>> {
        let target = match self.strip_refs(rt) {
            Ty::Box(i) => *i,
            Ty::Struct(sid) if self.prog.is_prelude_rc(self.prog.base_of(sid)) => *self.prog.structs[sid as usize].args.first()?,
            _ => return None,
        };
        if target.is_float() && matches!(name, "max" | "min" | "clamp") {
            return None;
        }
        // (a float has no Ord: `Rc::new(1.5).cmp(&b)` is E0599, as its `max` / `min` / `clamp` are the float's own)
        if !(tr == "Ord" && target.is_float()) && !self.lacks_cmp(target, &|| Some(target), tr, 0) {
            return Some(None);
        }
        let what = if matches!(rt, Ty::Ref(..)) { "reference" } else { "struct" };
        let message = format!("the method `{name}` exists for {what} `{}`, but its trait bounds were not satisfied", self.prog.tn(rt));
        Some(if !self.prog.holds_placeholder(target, 0) {
            Some(format!("{message} (E0599)"))
        } else {
            self.env_rigid.then(|| format!("{message} {RIGID_METHOD_BOUND}"))
        })
    }

    /// std's maps and sets ask their key's traits of most of their methods: HashMap's and HashSet's are of an impl
    /// `where K: Eq + Hash` (rustc's probe finds the method and reports the impl's bounds, E0599), BTreeMap's and
    /// BTreeSet's ask `K: Ord` of the method (E0277). The prelude's impls ask nothing (its maps hash and compare any key
    /// by builtins), so a call of one of those methods (id, with its instance's type arguments args) whose key surely
    /// lacks a trait (key_lacks) is reported here. None for any other call
    #[inline(never)]
    pub(crate) fn unmet_key_bound(&self, id: u32, sig: &FnSig, args: &[Ty]) -> Option<String> {
        let Some(owner @ Ty::Struct(sid)) = sig.self_ty else { return None };
        let base = self.prog.base_of(sid);
        let (key, traits, hashed): (&str, &[&str], bool) = match self.prog.structs[base as usize].name.as_str() {
            "HashMap" => ("K", &["Eq", "Hash"], true),
            "HashSet" => ("T", &["Eq", "Hash"], true),
            "BTreeMap" => ("K", &["Ord"], false),
            "BTreeSet" => ("T", &["Ord"], false),
            // (std's `impl<T: Ord, A: Allocator> BinaryHeap<T, A>` of push, pop, ..: E0599 as a HashMap's)
            "BinaryHeap" => ("T", &["Ord"], true),
            _ => return None,
        };
        if self.prog.struct_item.get(base as usize).is_none_or(|&i| i < self.prog.prelude_from) {
            return None;
        }
        let name = self.prog.names[id as usize].as_str();
        let name = name.rsplit(':').next().unwrap_or(name);
        // (std's methods that ask the key's traits: the rest (`len`, `iter`, `clear`, a HashMap's `retain`, ..) ask
        // nothing. The prelude's `__.._by_borrow` are its lookups by a borrowed key)
        // (`HashSet::from([1.5])`, `BinaryHeap::from_iter(v)`: std's impls of From and FromIterator ask the key's
        // traits as where clauses, E0277 at the call)
        let made = matches!(name, "from" | "from_iter");
        let asks = made || (name.starts_with("__") && name.ends_with("_by_borrow")) || match self.prog.structs[base as usize].name.as_str() {
            "HashMap" => matches!(name, "reserve" | "try_reserve" | "shrink_to_fit" | "shrink_to" | "entry" | "get" | "get_key_value"
                | "get_many_mut" | "contains_key" | "get_mut" | "insert" | "try_insert" | "remove" | "remove_entry" | "extend" | "__extend_pair_refs"),
            "HashSet" => matches!(name, "reserve" | "try_reserve" | "shrink_to_fit" | "shrink_to" | "difference" | "symmetric_difference"
                | "intersection" | "union" | "contains" | "get" | "get_or_insert" | "get_or_insert_with" | "is_disjoint" | "is_subset"
                | "is_superset" | "insert" | "replace" | "remove" | "take" | "extend" | "__extend_ref"),
            "BinaryHeap" => matches!(name, "push" | "pop" | "peek_mut" | "into_sorted_vec" | "append" | "retain" | "extend"),
            "BTreeMap" => matches!(name, "get" | "get_key_value" | "first_key_value" | "pop_first" | "last_key_value" | "pop_last"
                | "contains_key" | "get_mut" | "insert" | "try_insert" | "remove" | "remove_entry" | "retain" | "append" | "range"
                | "range_mut" | "entry" | "split_off" | "first_entry" | "last_entry" | "extend" | "__extend_pair_refs" | "__bt_find_borrowed"),
            _ => matches!(name, "range" | "difference" | "symmetric_difference" | "intersection" | "union" | "contains" | "get"
                | "is_disjoint" | "is_subset" | "is_superset" | "first" | "last" | "pop_first" | "pop_last" | "insert" | "replace"
                | "remove" | "take" | "retain" | "append" | "split_off" | "extend" | "__extend_ref"),
        };
        if !asks {
            return None;
        }
        let k = *args.get(sig.generics.iter().position(|(g, _)| g == key)?)?;
        let tr = traits.iter().find(|tr| self.key_lacks(k, tr, 0))?;
        let shown = crate::traits::display_ty(self.prog, k);
        if made {
            let part = self.key_lacking(k, tr, 0).unwrap_or(k);
            return Some(format!("the trait bound `{}: {tr}` is not satisfied {}", crate::traits::display_ty(self.prog, part), crate::traits::SOLVED_NO));
        }
        Some(if hashed {
            let map = crate::traits::hide_default_hasher(&crate::traits::display_ty(self.prog, self.prog.subst(owner, args)));
            format!("the method `{name}` exists for `{map}`, but its trait bounds were not satisfied: `{shown}: {tr}` {RIGID_METHOD_BOUND}")
        } else {
            format!("the trait bound `{shown}: {tr}` is not satisfied {}", crate::traits::SOLVED_NO)
        })
    }

    /// A BTreeMap's or a BTreeSet's `range::<Q, R>` (its instance's type arguments args) whose range R is surely no
    /// `RangeBounds<Q>`: a std range (`a..b`, `a..`, .., or a pair of Bounds) whose ends are neither Q nor `&Q`. Q is
    /// the key's own type where nothing else decides it (rustc's message names the key: `RangeFrom<&str>:
    /// RangeBounds<u8>`). Only of a key that borrows as itself alone (a number, a bool, a char or a tuple), where Q
    /// can be nothing else. None for any other
    #[cold]
    #[inline(never)]
    pub(crate) fn unmet_range_borrow(&self, sig: &FnSig, args: &[Ty]) -> Option<String> {
        let Some(Ty::Struct(sid)) = sig.self_ty else { return None };
        let base = self.prog.base_of(sid);
        let key = match self.prog.structs[base as usize].name.as_str() {
            "BTreeMap" => "K",
            "BTreeSet" => "T",
            _ => return None,
        };
        let std = |b: u32| self.prog.struct_item.get(b as usize).is_some_and(|&i| i >= self.prog.prelude_from);
        if !std(base) {
            return None;
        }
        let at = |g: &str| sig.generics.iter().position(|(n, _)| n == g).and_then(|i| args.get(i).copied());
        let (k, q, r) = (at(key)?, at("Q")?, at("R")?);
        if [k, q, r].iter().any(|&t| self.prog.has_param(t) || self.prog.holds_placeholder(t, 0)) {
            return None;
        }
        let only_itself = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char)
            || matches!(t, Ty::Struct(s) if self.prog.is_tuple(self.prog.base_of(s)));
        if k != q || !only_itself(k) {
            return None;
        }
        // (the type of the range's ends: a std range's argument, or that of a pair of Bounds)
        let Ty::Struct(rs) = r else { return None };
        let rb = self.prog.base_of(rs);
        let rname = self.prog.structs[rb as usize].name.as_str();
        let ends = if std(rb) && matches!(rname, "Range" | "RangeFrom" | "RangeTo" | "RangeInclusive" | "RangeToInclusive") {
            *self.prog.structs[rs as usize].args.first()?
        } else if self.prog.is_tuple(rb) && let [Ty::Struct(a), Ty::Struct(b)] = self.prog.structs[rs as usize].args[..]
            && self.prog.structs[self.prog.base_of(a) as usize].name == "Bound" && std(self.prog.base_of(a)) && a == b
        {
            *self.prog.structs[a as usize].args.first()?
        } else {
            return None;
        };
        // (ends that differ from Q in their integers alone, a literal the inference left at i32, are left to the
        // inference's gap: no error of zustc's own)
        fn ints_apart(p: &crate::program::Program, a: Ty, b: Ty, depth: u32) -> bool {
            a == b || depth < 8 && match (a, b) {
                _ if a.is_int() && b.is_int() => true,
                (Ty::Ref(m, x), Ty::Ref(n, y)) => m == n && ints_apart(p, *x, *y, depth + 1),
                (Ty::Struct(x), Ty::Struct(y)) => p.base_of(x) == p.base_of(y)
                    && p.structs[x as usize].args.len() == p.structs[y as usize].args.len()
                    && p.structs[x as usize].args.iter().zip(&p.structs[y as usize].args).all(|(&x, &y)| ints_apart(p, x, y, depth + 1)),
                _ => false,
            }
        }
        if ints_apart(self.prog, ends, q, 0) || matches!(ends, Ty::Ref(_, i) if ints_apart(self.prog, *i, q, 0)) {
            return None;
        }
        let range = crate::traits::display_ty(self.prog, r);
        let std_range = !self.prog.is_tuple(rb);
        Some(format!("the trait bound `{}{range}: RangeBounds<{}>` is not satisfied (E0277)", if std_range { "std::ops::" } else { "" }, crate::traits::display_ty(self.prog, k)))
    }

    /// A map's key type t surely lacks std's trait tr (Eq, Hash or Ord) whatever the instance is: a float; a type of the
    /// program's, which `implements` judges by its impls and derives; a type parameter's placeholder whose bounds give
    /// none (placeholder_lacks) in an instance whose environment is its bounds alone (env_rigid); a reference, Box,
    /// array or tuple of one
    fn key_lacks(&self, t: Ty, tr: &str, depth: u32) -> bool {
        self.key_lacking(t, tr, depth).is_some()
    }

    /// The part of t that surely lacks std's trait tr (key_lacks): t itself, or the element, field or type argument
    /// that does (`f64` of an `Option<f64>` or a `&(f64, u8)`), as rustc names the nested obligation that fails
    pub(crate) fn key_lacking(&self, t: Ty, tr: &str, depth: u32) -> Option<Ty> {
        if depth > 8 {
            return None;
        }
        match t {
            Ty::F32 | Ty::F64 => Some(t),
            Ty::Ref(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => self.key_lacking(*i, tr, depth + 1),
            Ty::Struct(s) => {
                let b = self.prog.base_of(s);
                if self.prog.is_tuple(b) {
                    return self.prog.structs[s as usize].fields.iter().find_map(|f| self.key_lacking(f.1, tr, depth + 1));
                }
                if self.prog.structs[s as usize].placeholder.is_some() {
                    // (a type parameter's, not an associated type's, whose trait's where clauses may give it more)
                    return (self.env_rigid && self.prog.is_placeholder(s) && self.prog.assoc_placeholder_of(s).is_none()
                        && self.prog.tdb.placeholder_lacks(self.prog, t, tr)).then_some(t);
                }
                // (std's Option, Vec, Reverse, ..: by their type arguments, `impl<T: Ord> Ord for Option<T>`)
                if self.prog.compares_by_args(b) {
                    return self.prog.structs[s as usize].args.iter().find_map(|&a| self.key_lacking(a, tr, depth + 1));
                }
                (self.prog.struct_item.get(b as usize).is_some_and(|&i| i < self.prog.prelude_from)
                    && !self.prog.closure_of_struct.contains_key(&b)
                    && !self.prog.has_param(t)
                    && !self.prog.holds_placeholder(t, 0)
                    && !self.prog.implements(t, tr)).then_some(t)
            }
            _ => None,
        }
    }

    /// std's Iterator::max / min / cmp ask `Self::Item: Ord`, and its collect into a set, a map or a heap asks what
    /// the key's impl of FromIterator does (`impl<T: Eq + Hash, S: BuildHasher + Default> FromIterator<T> for
    /// HashSet<T, S>`, `T: Ord` of a BTreeSet's or a BinaryHeap's). The prelude's ask nothing (they compare and hash
    /// by builtins), so a call of one (id, with its instance's type arguments args) whose item or key surely lacks the
    /// trait (key_lacking) is E0277 here, named by the part that lacks it. None for any other call
    #[cold]
    #[inline(never)]
    pub(crate) fn unmet_item_bound(&self, id: u32, sig: &FnSig, args: &[Ty]) -> Option<String> {
        match self.prog.names[id as usize].path_tail()? {
            "max" | "min" | "cmp" => self.first_lacking(self.iterator_item(*args.first()?)?, &["Ord"]),
            // (`it.sum::<i32>()` of items that no Sum of an i32's is over)
            method @ ("sum" | "product") => {
                let s = *args.get(sig.generics.iter().position(|(g, _)| g == "S")?)?;
                self.unmet_item_goal(s, if method == "sum" { "Sum" } else { "Product" }, self.iterator_item(*args.first()?)?)
            }
            "unzip" => {
                let at = |g: &str| sig.generics.iter().position(|(n, _)| n == g).and_then(|i| args.get(i)).copied();
                [("X", "A"), ("Y", "B")].iter().find_map(|(of, item)| self.unmet_item_goal(at(of)?, "Extend", at(item)?))
            }
            "collect" => {
                let c = *args.get(sig.generics.iter().position(|(g, _)| g == "C")?)?;
                self.unmet_item_goal(c, "FromIterator", self.iterator_item(*args.first()?)?)
            }
            _ => None,
        }
    }

    /// The items of an iterator: Iterator's `Item`, not another trait's of the name that its type has too
    pub(crate) fn iterator_item(&self, t: Ty) -> Option<Ty> {
        self.prog.assoc_of_trait(t, "Item", "Iterator").or_else(|| self.prog.assoc_of(t, "Item"))
    }

    /// The bound on the keys of a set, a map or a heap (of std's, c) that they surely do not meet
    fn unmet_keys(&self, c: Ty) -> Option<String> {
        let Ty::Struct(sid) = c else { return None };
        let traits: &[&str] = match self.std_struct_name(sid) {
            "HashMap" | "HashSet" => &["Eq", "Hash"],
            "BTreeMap" | "BTreeSet" | "BinaryHeap" => &["Ord"],
            _ => return None,
        };
        self.first_lacking(*self.prog.structs[sid as usize].args.first()?, traits)
    }

    fn first_lacking(&self, t: Ty, traits: &[&str]) -> Option<String> {
        let (tr, part) = traits.iter().find_map(|tr| self.key_lacking(t, tr, 0).map(|p| (tr, p)))?;
        Some(format!("the trait bound `{}: {tr}` is not satisfied {}", crate::traits::display_ty(self.prog, part), crate::traits::SOLVED_NO))
    }

    /// `t: tr<item>` that no impl gives, `i32: Sum<N>`, `String: FromIterator<N>`, as the error of the Iterator's method
    /// that asks it
    #[cold]
    pub(crate) fn unmet_item_goal(&self, t: Ty, tr: &str, item: Ty) -> Option<String> {
        let prog = self.prog;
        if prog.user_traits.contains(tr) {
            return None;
        }
        let bound = format!("{tr}<__Item>");
        let message = if prog.names_placeholder(t, 0) || prog.names_placeholder(item, 0) {
            prog.tdb.caller_lacks(prog, t, &bound, "", None, &["__Item"], &[item])?
        } else {
            let failed = prog.std_bound_fails(t, &bound, &|_| Some(item))?;
            format!("the trait bound `{}: {}` is not satisfied {}", crate::traits::display_ty(prog, t), crate::traits::bound_text(&failed), crate::traits::SOLVED_NO)
        };
        // (rustc's words, about what an Option or a Result is made of: `Option<String>` of `Option<u8>`s)
        let (mut whole, mut part) = (t, item);
        while let (Ty::Struct(a), Ty::Struct(b)) = (whole, part) {
            let same = matches!(self.std_struct_name(a), "Option" | "Result") && prog.base_of(a) == prog.base_of(b);
            match (prog.structs[a as usize].args.as_slice(), prog.structs[b as usize].args.as_slice()) {
                ([a, x @ ..], [b, y @ ..]) if same && x == y => (whole, part) = (*a, *b),
                _ => break,
            }
        }
        let shown = |t: Ty| crate::traits::display_ty(prog, t);
        Some(match tr {
            "Sum" => format!("a value of type `{}` cannot be made by summing an iterator over elements of type `{}` {}", shown(whole), shown(part), crate::traits::SOLVED_NO),
            "Product" => format!("a value of type `{}` cannot be made by multiplying all elements of type `{}` from an iterator {}", shown(whole), shown(part), crate::traits::SOLVED_NO),
            "FromIterator" => self.unmet_keys(whole).unwrap_or_else(|| {
                format!("a value of type `{}` cannot be built from an iterator over elements of type `{}` {}", shown(whole), shown(part), crate::traits::SOLVED_NO)
            }),
            _ => message,
        })
    }

    /// A struct of the program's (behind references) with a Deref impl and no impl of tr (Ord / PartialOrd), nor a
    /// method of the name: rustc's probe passes over its steps and goes on to what it derefs to, `y.cmp(&5)` /
    /// `y.max(5)` of a `Y: Deref<Target = i32>` (i32's), not the comparison helpers' Self = Y. A generic struct's
    /// instance by its definition's (`W<i32>` of a `struct W<T>` with no impl of tr for any W)
    #[inline(never)]
    pub(crate) fn deref_lacks_cmp(&self, t: Ty, name: &str, tr: &str) -> bool {
        let Ty::Struct(sid) = self.strip_refs(t) else { return false };
        let base = self.prog.base_of(sid);
        // (std's Rc / Arc are by their targets' traits (unmet_ptr_cmp): only a float's, which is not Ord, goes on to
        // the target's own methods, `rc.max(1.0)` of an `Rc<f64>`; a float has no `cmp`, E0599 at the Rc's)
        if self.prog.is_prelude_rc(base) {
            return tr == "Ord" && name != "cmp" && self.prog.structs[sid as usize].args.first().is_some_and(|a| a.is_float());
        }
        (self.prog.has_deref(sid) || self.prog.has_deref(base))
            && self.prog.method(sid, name).is_none() && self.prog.self_default_method(sid, name).is_none()
            && (self.lacks_cmp(t, &|| Some(t), tr, 0)
                || base != sid && !self.prog.derived.get(&base).is_some_and(|d| d.iter().any(|x| x == tr))
                    && self.lacks_cmp(Ty::Struct(base), &|| Some(Ty::Struct(base)), tr, 0))
    }

    /// A struct of the program in t that does not implement tr (PartialEq / PartialOrd), the type of a comparison's
    /// operands: itself, the elements of an array / slice / tuple, behind references. A prelude type or a generic
    /// struct's instance is left to the impls it has
    pub(crate) fn lacks_cmp(&self, t: Ty, rt: &dyn Fn() -> Option<Ty>, tr: &str, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        match t {
            // (`impl PartialEq for &X`: the reference's own impl, before its target's)
            Ty::Ref(_, i) => {
                let own = self.prog.ref_impls.contains(&(t, tr.to_string()))
                    || self.prog.ref_impl_pat_holds(t, tr);
                !own && self.lacks_cmp(*i, &|| match rt() { Some(Ty::Ref(_, r)) => Some(*r), _ => None }, tr, depth + 1)
            }
            // (`impl PartialEq<R> for [N; 1]`: an impl for arrays / slices of the program's answers the comparison as a
            // whole, before its elements)
            Ty::Array(i, _) | Ty::Slice(i) => {
                // (elements first: only when they lack the trait is an impl for the whole looked for)
                if !self.lacks_cmp(*i, &|| match rt() { Some(Ty::Array(r, _) | Ty::Slice(r)) => Some(*r), _ => None }, tr, depth + 1) {
                    return false;
                }
                // (the program's own impls: the prelude's are for elements that are PartialEq themselves)
                let own = |f: u32| self.prog.item_of.get(f as usize).copied().flatten().is_some_and(|ii| ii < self.prog.prelude_from);
                // (an impl whose Self is this operand and whose right-hand side is the other operand (when known):
                // `impl PartialEq<RR> for [NN; 1]` answers `[NN] == RR`, not `[NN] == [NN]`)
                let r = rt();
                let fits = |f: u32| {
                    let sig = &self.prog.sigs[f as usize];
                    let (Some(&Ty::Ref(_, ps)), Some(&Ty::Ref(_, pr))) = (sig.params.first(), sig.params.get(1)) else { return false };
                    let mut sol = vec![None; sig.generics.len()];
                    self.prog.match_ty(*ps, t, &mut sol) && r.is_none_or(|r| self.prog.match_ty(*pr, r, &mut sol))
                };
                let fs = if tr == "PartialEq" { &self.prog.peq } else { &self.prog.pord };
                let whole = fs.iter().any(|&f| own(f) && (self.prog.names[f as usize].starts_with("__array::") || self.prog.names[f as usize].starts_with("__slice::")) && fits(f))
                    || self.prog.prim_method(t, if tr == "PartialEq" { "eq" } else { "partial_cmp" }).is_some_and(|f| own(f) && fits(f));
                !whole
            }
            // (a float has neither Ord nor Eq: `1.5f64.cmp(&b)`, `(1.5, 2).cmp(&c)`)
            Ty::F32 | Ty::F64 => matches!(tr, "Ord" | "Eq"),
            // (std's Box, Rc and Arc compare by their targets, `impl<T: ?Sized + PartialOrd> PartialOrd for Box<T>`)
            Ty::Box(i) => self.lacks_cmp(*i, &|| match rt() { Some(Ty::Box(r)) => Some(*r), _ => None }, tr, depth + 1),
            Ty::Struct(sid) if self.prog.is_prelude_rc(self.prog.base_of(sid)) => {
                let Some(&i) = self.prog.structs[sid as usize].args.first() else { return false };
                let r = rt();
                self.lacks_cmp(i, &|| match r { Some(Ty::Struct(r)) => self.prog.structs[r as usize].args.first().copied(), _ => None }, tr, depth + 1)
            }
            Ty::Struct(sid) => {
                if self.prog.is_placeholder(sid) {
                    // (a type parameter's, or a closed projection's, `T::Z` that no bound or where clause gives a value
                    // or a trait: its bounds are all it has)
                    return self.env_rigid && !self.prog.user_traits.contains(tr)
                        && !self.prog.fn_preds.contains_key(&self.root)
                        && (self.prog.placeholder_owner(sid).is_some() || self.prog.assoc_placeholder_closed(sid))
                        && self.prog.tdb.placeholder_lacks(self.prog, t, tr);
                }
                let b = self.prog.base_of(sid);
                if self.prog.is_tuple(b) {
                    // (a tuple compares with its own type only, `impl<A: PartialEq, ..> PartialEq for (A, ..)`: each field
                    // against its own type)
                    return self.prog.structs[sid as usize].fields.iter().any(|f| self.lacks_cmp(f.1, &|| Some(f.1), tr, depth + 1));
                }
                // (std's Option, Result, Vec, Reverse, ..: by their type arguments, `impl<T: Ord> Ord for Option<T>`)
                if self.prog.compares_by_args(b) {
                    return self.prog.structs[sid as usize].args.iter().any(|&a| self.lacks_cmp(a, &|| Some(a), tr, depth + 1));
                }
                let user = self.prog.struct_item.get(b as usize).is_some_and(|&i| i < self.prog.prelude_from);
                // (`impl PartialEq<i32> for S`: an impl for another right-hand side counts, looked for only when the
                // plain one is missing)
                // (an impl of the trait (derived or written), not an inherent `eq` / `partial_cmp`, which
                // Program::implements also counts)
                let known = b == sid || self.env_rigid && self.prog.item_crate.is_empty() && !self.prog.has_mods
                    && self.prog.holds_placeholder(t, 0);
                // (a derived impl is for arguments that hold the trait, `impl<T: PartialEq> PartialEq for P<T>`: `P<N>`
                // with an N that lacks it lacks it too)
                if user && b != sid && !self.prog.blanket_traits.contains(tr)
                    && self.prog.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == tr))
                    && self.prog.structs[sid as usize].args.iter().any(|&a| self.lacks_cmp(a, &|| Some(a), tr, depth + 1))
                {
                    return true;
                }
                user && known && !self.prog.impls.contains(&(b, tr.to_string())) && !self.prog.blanket_traits.contains(tr)
                    && !{
                        // (`impl PartialEq<i32> for S`: the functions `S::<PartialEq<i32>>::eq`, which `==` picks directly)
                        let fs = if tr == "PartialEq" { &self.prog.peq } else { &self.prog.pord };
                        let n = &self.prog.structs[b as usize].name;
                        fs.iter().any(|&f| self.prog.names[f as usize].strip_prefix(n.as_str()).is_some_and(|r| r.starts_with("::<")))
                    }
            }
            _ => false,
        }
    }

    /// Compare raw pointer values, using metadata to break ties between wide pointers.
    pub(crate) fn raw_ptr_less(&mut self, left: Value, right: Value, ty: Ty, inclusive: bool) -> Value {
        let order = if inclusive { IntCC::UnsignedLessThanOrEqual } else { IntCC::UnsignedLessThan };
        if !ty.is_fat() {
            return self.b.ins().icmp(order, left, right);
        }
        let left_addr = self.load_pointer_word(left, 0);
        let right_addr = self.load_pointer_word(right, 0);
        let left_metadata = self.load_fat_metadata(left, 0);
        let right_metadata = self.load_fat_metadata(right, 0);
        let address_less = self.b.ins().icmp(IntCC::UnsignedLessThan, left_addr, right_addr);
        let address_equal = self.b.ins().icmp(IntCC::Equal, left_addr, right_addr);
        let metadata_order = self.b.ins().icmp(order, left_metadata, right_metadata);
        let tied = self.b.ins().band(address_equal, metadata_order);
        self.b.ins().bor(address_less, tied)
    }

    /// `a op b` (Expr::Binary) and the compound assignment `a op= b` (Expr::AssignOp)
    pub(crate) fn binary(&mut self, e: &Expr, expected: Option<Ty>, receiver_first: bool) -> R<V> {
        let (op, left, right, assign) = match e {
            Expr::Binary(op, l, r, _) => (op.as_str(), &**l, &**r, false),
            Expr::AssignOp(op, l, r, _) => (op.as_str(), &**l, &**r, true),
            _ => unreachable!(),
        };
        if !self.texts.path_ops.is_empty() && let Expr::Binary(_, _, _, sp) = e
            && self.texts.path_ops.contains(&(sp.at, crate::ast_infer::expr_hash(e)))
        {
            let callee = Expr::Path(None, crate::acg::path_of("__exr_path_cmp"));
            let call = Expr::Call(Box::new(callee), vec![left.clone(), right.clone()]);
            let zero = Expr::Lit("0i32".into(), Default::default());
            let cmp = self.keep_expr(Expr::Binary(op.into(), Box::new(call), Box::new(zero), *sp));
            return self.expr(cmp, expected);
        }
        // (`s[r] == s[k]` with Range values: the operands as their written ranges (quick-xml, #304), so the comparison
        // sees the slices the type inference saw)
        if (matches!(left, Expr::Index(..)) || matches!(right, Expr::Index(..))) && crate::ast_infer::RANGE_VALUES.load(std::sync::atomic::Ordering::Relaxed) {
            // A comparison borrows its left place while computing the right.
            // Evaluate each range once, in order, before comparing the views.
            if let Expr::Binary(op, _, _, span) = e
                && is_cmp(op)
                && (self.call_range_index(left).is_some() || self.call_range_index(right).is_some())
            {
                // Before borrowing, distinguish [T] from &[T]. Both
                // would otherwise be compared as fat pointers.
                if self.user_code && let (Some(a), Some(b)) = (self.peek(left), self.peek(right))
                    && matches!((a, b), (Ty::Slice(_), Ty::Ref(_, Ty::Slice(_))) | (Ty::Ref(_, Ty::Slice(_)), Ty::Slice(_)))
                {
                    return Err(self.at(self.op_pos(e), format!("can't compare `{}` with `{}` (E0277)", self.prog.tn(a), self.prog.tn(b))));
                }
                let mut stmts = vec![];
                let mut borrow = |name: &str, value: Expr| {
                    let init = Expr::Ref(false, Box::new(value));
                    let pat = crate::parse::Pat::Ident(false, false, name.into(), None);
                    stmts.push(crate::parse::Stmt::Let(pat, None, Some(init), None, Default::default()));
                    Box::new(Expr::Unary("*".into(), Box::new(path_expr(name)), Default::default()))
                };
                let l = borrow("cmp#lhs", left.clone());
                let r = borrow("cmp#rhs", right.clone());
                stmts.push(crate::parse::Stmt::Expr(Expr::Binary(op.clone(), l, r, *span), false));
                let blk = self.keep_expr(Expr::Block(None, false, crate::parse::Block { stmts, spos: Default::default() }));
                return self.expr(blk, expected);
            }
            let (nl, nr) = (self.range_value_index(left), self.range_value_index(right));
            if nl.is_some() || nr.is_some() {
                let l = Box::new(nl.unwrap_or_else(|| left.clone()));
                let r = Box::new(nr.unwrap_or_else(|| right.clone()));
                let ne = match e {
                    Expr::Binary(op, _, _, sp) => Expr::Binary(op.clone(), l, r, *sp),
                    Expr::AssignOp(op, _, _, sp) => Expr::AssignOp(op.clone(), l, r, *sp),
                    _ => unreachable!(),
                };
                let ne: &Expr = self.keep_expr(ne);
                return self.binary(ne, expected, receiver_first);
            }
        }
        // (a fn item has no `==`: only fn pointers compare, `f as fn() == g as fn()`; nor has a local that a `let`
        // with no type written bound to one, `let p = foo;`, or a clone of one, whose type is the item's own, `fn()
        // {foo}`, E0369 in rustc's words)
        if !assign && self.user_code && is_cmp(op) && let Some(item) = self.fn_item_value(left) {
            let pos = if let Expr::Binary(_, _, _, sp) = e { sp.start } else { SP };
            if self.prog.sigs[item as usize].is_generic() {
                return err(pos, format!("binary operation `{op}` cannot be applied to a fn item (cast it to a fn pointer)"));
            }
            return err(pos, format!("binary operation `{op}` cannot be applied to type `{}` (E0369)", self.fn_item_ty_shown(item)));
        }
        // Primitive arithmetic is overloaded for both owned and borrowed
        // operands. The result type cannot select the RHS of an Into call.
        if !assign && self.user_code && !self.concrete_generic_inst && matches!(op, "+" | "-" | "*" | "/" | "%" | "<<" | ">>" | "&" | "|" | "^")
            && let Expr::MethodCall(x, method, args, inputs, span) = strip_paren(right)
            && method == "into" && args.is_empty() && inputs.is_empty()
            && self.peek(left).is_some_and(|t| t.is_int() || t.is_float())
            && self.peek(x).is_some_and(|t| t.is_int() || t.is_float())
            && matches!(strip_paren(x), Expr::Path(..) | Expr::Lit(..))
            && !matches!(self.gen_ty(x, 0), Some(Ty::Param(_)))
        {
            return Err(self.at(span.at, "type annotations needed for the conversion target (E0283)".to_owned()));
        }
        // (`s == x.try_into().unwrap()` / `s == x.into()` with s a String: its PartialEq impls are several (`str`,
        // `&str`, `String`, `Path`, ..), so nothing chooses the conversion's target (E0283 at the conversion). Not in
        // a concrete instance of a generic fn: there `x: T` is a String, but the body's `T: Into<String>` chose it)
        if !assign && matches!(op, "==" | "!=") && self.user_code && !self.concrete_generic_inst
            && let Some(Ty::Struct(ls)) = self.peek(left)
            && self.prog.structs[self.prog.base_of(ls) as usize].name == "String"
            && self.prog.struct_item.get(self.prog.base_of(ls) as usize).is_some_and(|&ii| ii >= self.prog.prelude_from)
        {
            let conv = match strip_paren(right) {
                Expr::MethodCall(r, m, g, a, _) if matches!(m.as_str(), "unwrap" | "expect") && g.is_empty() => match strip_paren(r) {
                    c @ Expr::MethodCall(_, m2, g2, a2, _) if m2 == "try_into" && g2.is_empty() && a2.is_empty() && a.len() <= 1 => Some(c),
                    _ => None,
                },
                c @ Expr::MethodCall(_, m, g, a, _) if m == "into" && g.is_empty() && a.is_empty() => Some(c),
                _ => None,
            };
            if let Some(Expr::MethodCall(recv, _, _, _, sp)) = conv
                && self.peek(recv).is_some_and(|t| matches!(t, Ty::Ref(_, Ty::Str)) || matches!(t, Ty::Struct(s) if self.prog.structs[self.prog.base_of(s) as usize].name == "String"))
            {
                return Err(self.at(sp.at, "type annotations needed (E0283)".to_string()));
            }
        }
        // (`()` compares equal to itself and orders as equal: there are no bits to compare; `&()` too. The operands
        // are still evaluated, for what they do)
        if !assign && is_cmp(op) {
            let strip = |t: Option<Ty>| {
                let mut t = t?;
                while let Ty::Ref(_, i) = t {
                    t = *i;
                }
                Some(t)
            };
            // (the same type on both sides: `() == &()` is E0308, as any comparison of a value with a reference)
            if strip(self.peek(left)) == Some(Ty::Unit) && strip(self.peek(right)) == Some(Ty::Unit) && self.peek(left) == self.peek(right) {
                self.expr(left, None)?;
                self.expr(right, None)?;
                let v = matches!(op, "==" | "<=" | ">=") as i64;
                return Ok((Some(self.b.ins().iconst(types::I8, v)), Ty::Bool));
            }
        }
        // Short-circuit evaluation
        // (a chain of one operator (`a && b && c`) is lowered as one: each operand's short-circuit goes to the end, so
        // the borrow check sees that c runs only after b did, as rustc's control flow does)
        if !assign && (op == "&&" || op == "||") {
            let mut ops: Vec<&Expr> = vec![right];
            let mut l0 = left;
            while let Expr::Binary(o, a, b, _) = l0 {
                if o != op {
                    break;
                }
                ops.push(b);
                l0 = a;
            }
            ops.push(l0);
            ops.reverse();
            let last = ops.pop().unwrap();
            let merge = self.b.create_block();
            let res = self.b.append_block_param(merge, types::I8);
            for (i, x) in ops.into_iter().enumerate() {
                let (l, lt) = self.expr(x, Some(Ty::Bool))?;
                self.same(SP, lt, Ty::Bool)?;
                let Some(l) = l else {
                    // (the first operand diverges: so does the whole. A later one: the operands before it may
                    // short-circuit to the end, whose value is the chain's)
                    if i == 0 {
                        return Ok((None, Ty::Never));
                    }
                    self.b.ins().trap(TrapCode::unwrap_user(1));
                    self.b.switch_to_block(merge);
                    return Ok((Some(res), Ty::Bool));
                };
                let rhs_blk = self.b.create_block();
                if op == "&&" {
                    self.b.ins().brif(l, rhs_blk, &[], merge, &[l]);
                } else {
                    self.b.ins().brif(l, merge, &[l], rhs_blk, &[]);
                }
                self.b.switch_to_block(rhs_blk);
            }
            let right = last;
            let (r, rt) = self.expr(right, Some(Ty::Bool))?;
            self.same(SP, rt, Ty::Bool)?;
            match r {
                Some(r) => self.b.ins().jump(merge, &[r]),
                None => self.b.ins().trap(TrapCode::unwrap_user(1)),
            };
            self.b.switch_to_block(merge);
            return Ok((Some(res), Ty::Bool));
        }

        // Check arithmetic in the generic body's placeholder environment. A reference can have its own
        // operator impl or where bound, independently of the referent's bounds.
        let arithmetic = match op {
            "+" => Some("Add"),
            "-" => Some("Sub"),
            "*" => Some("Mul"),
            "/" => Some("Div"),
            "%" => Some("Rem"),
            _ => None,
        };
        let placeholder_lhs = arithmetic.filter(|_| self.prog.any_placeholder()).and_then(|tr| self.peek(left).map(|lhs| (lhs, tr)));
        if let Some((lt @ Ty::Ref(_, Ty::Struct(sid)), tr)) = placeholder_lhs {
            if !assign && self.user_code && self.env_rigid && self.prog.is_placeholder(*sid)
                && self.prog.item_crate.is_empty() && !self.prog.user_traits.contains(tr)
                && !self.prog.ref_impls_trait(tr) && !self.prog.blanket_traits.contains(tr)
            {
                let message = self.cannot_op(op, lt, right).replace("(E0369)", RIGID_OPERATOR);
                return Err(self.at(self.op_pos(e), message));
            }
            if self.prog.structs[*sid as usize].placeholder.is_some() && self.peek(right).is_some_and(|r| !matches!(r, Ty::Ref(..) | Ty::Struct(_))) {
                return err(SP, "an operator on a reference to a type parameter and a value of another type");
            }
            // (`&a + a` with `a: N`: no bound of N's is for `&N`. Reported only when no where clause may give it, which
            // placeholder_mismatch tells)
            if let (Some(Ty::Struct(_)), "+" | "-" | "*" | "/" | "%", false) = (self.peek(right), op, assign) {
                if self.prog.structs[*sid as usize].placeholder.is_some() {
                    return Err(self.at(self.op_pos(e), self.cannot_op(op, lt, right)));
                }
            }
        }
        if let Some((lt @ Ty::Struct(sid), tr)) = placeholder_lhs {
            if let Some(bs) = &self.prog.structs[sid as usize].placeholder {
                // (the trait of the operator's form, `AddAssign` for `+=`; a bound's supertraits give it too
                // (`trait Sum: Add<Output = Self>`); a bound zustc does not know may)
                let want = if assign { format!("{tr}Assign") } else { tr.to_string() };
                let prog = self.prog;
                fn gives(prog: &Program, n: &str, want: &str, depth: u32) -> bool {
                    let n = n.rsplit("::").next().unwrap_or(n).trim();
                    n == want
                        || depth < 8 && prog.trait_supers.get(n).is_some_and(|ss| ss.iter().any(|s| gives(prog, s.split('<').next().unwrap_or(s), want, depth + 1)))
                        || !prog.traits.contains_key(n) && !matches!(n, "Copy" | "Clone" | "Debug" | "Display" | "PartialEq" | "Eq" | "PartialOrd" | "Ord" | "Hash" | "Default" | "Sized" | "Send" | "Sync")
                            && !["Add", "Sub", "Mul", "Div", "Rem"].iter().any(|o| n == *o || n == format!("{o}Assign"))
                }
                let named = |b: &String| b.split('<').next().is_some_and(|n| gives(prog, n, &want, 0));
                if !bs.iter().any(named) {
                    let m = if assign {
                        format!("binary assignment operation `{op}=` cannot be applied to type `{}` (E0368)", self.prog.tn(lt).replace('#', ""))
                    } else {
                        let message = self.cannot_op(op, lt, right);
                        if self.env_rigid { message.replace("(E0369)", RIGID_OPERATOR) } else { message }
                    };
                    return Err(self.at(self.op_pos(e), m));
                }
                // (a bound with the operator's right side, `A: Add<B>` / where `Ul: Add<Ur>` (typenum): as its method,
                // `a.add(b)`, whose Rhs is the bound's, not the numeric path's `A + A`)
                let rhs_arg = |b: &str| b.split_once('<').is_some_and(|(n, a)| n.rsplit("::").next().unwrap_or(n).trim() == want && !a.trim_start().starts_with("Output"));
                // (or a supertrait of a bound with it, `type MontyForm: MontyForm` of `trait MontyForm: Add<Output = Self> +
                // for<'a> Add<&'a Self, Output = Self>` (crypto-bigint, crypto-primes' `one.clone() + &one`): not the
                // numeric path, whose E0308 for the `&` right side is no error of rustc's. A placeholder's lookup does not
                // find std's `add` through the supertrait, and its instance is then not checked, as one of a fn with the
                // bound `T: Add<&T>` written on it is not)
                fn super_rhs(prog: &Program, b: &str, rhs_arg: &dyn Fn(&str) -> bool, depth: u32) -> bool {
                    let n = b.split('<').next().unwrap_or(b).trim();
                    let n = n.rsplit("::").next().unwrap_or(n);
                    let bare = |s: &str| -> String {
                        let s = s.trim_start();
                        match s.strip_prefix("for").map(str::trim_start).filter(|r| r.starts_with('<')).and_then(|r| r.split_once('>')) {
                            Some((_, rest)) => rest.trim_start().to_string(),
                            None => s.to_string(),
                        }
                    };
                    depth < 8
                        && (prog.trait_super_args.get(n).is_some_and(|(_, sups)| sups.iter().any(|s| rhs_arg(&bare(s))))
                            || prog.trait_supers.get(n).is_some_and(|ss| ss.iter().any(|s| !s.starts_with('#') && super_rhs(prog, s, rhs_arg, depth + 1))))
                }
                // (and `a op= b` by a bound with the right side, `T: MulAssign<u8>` (moxcms' Rgb<T>): `a.mul_assign(b)`;
                // not of a right side of the left's own type, which `T: MulAssign` may give as well)
                // (or a bound that names the operator's trait itself for the left's own type, `T: Add<Output = T>` with
                // `a + b` of two T: its method too, which the placeholder's bounds give; the numeric path has no
                // operator for a placeholder, and the instance was not checked (`c + a` of a moved a, E0382))
                let direct = |b: &String| {
                    let n = b.split('<').next().unwrap_or(b).trim();
                    n.rsplit("::").next().unwrap_or(n) == want && !b.contains("for<")
                };
                // (the compound assignments' traits the prelude does not declare, so that the call would find no method:
                // `a += b` moves b and then borrows a mutably, `{ let r = b; let _ = &mut a; }`)
                if assign && self.user_code && !prog.traits.contains_key(&want) && self.peek(right).is_some_and(|r| {
                    r == lt && bs.iter().any(direct) || matches!(self.placeholder_bound_targs(sid, &want).as_deref(), Some(&[Some(t)]) if t == r)
                }) {
                    let at = expr_start(left);
                    let bind = |pat, init| crate::parse::Stmt::Let(pat, None, Some(init), None, at);
                    let stmts = vec![
                        bind(crate::parse::Pat::Ident(false, false, "__op_rhs".into(), None), right.clone()),
                        bind(crate::parse::Pat::Wild, Expr::Ref(true, Box::new(paren(left)))),
                    ];
                    let ne = self.keep_expr(Expr::Block(None, false, crate::parse::Block { stmts, spos: Default::default() }));
                    return self.expr(ne, None);
                }
                if bs.iter().any(|b| rhs_arg(b) || super_rhs(prog, b, &rhs_arg, 0)) && (!assign || self.peek(right).is_some_and(|r| r != lt))
                    || self.user_code && bs.iter().any(direct) && self.peek(right) == Some(lt)
                {
                    let m = if assign { format!("{}_assign", tr.to_ascii_lowercase()) } else { tr.to_ascii_lowercase() };
                    let ne = self.keep_expr(mcall(paren(left), &m, vec![right.clone()]));
                    // (a compound assignment reserves its mutable borrow while the right side is evaluated)
                    if assign {
                        self.bk.op_assign_call = ne as *const Expr as usize;
                    } else {
                        self.bk.op_call = ne as *const Expr as usize;
                    }
                    return self.expr(ne, expected);
                }
            }
        }
        let left_ty = self.peek(left);
        // (a primitive against an object, `1u8 == *a` of an `a: &dyn PartialEq<u8>`: std's comparison impls of a
        // primitive have the primitive on the right (E0308 at the object))
        // (unless the program compares the primitive with something of its own, `impl PartialEq<dyn Local> for u8`)
        if !assign && self.prog.has_dyn && is_cmp(op) && self.user_code
            && let Some(lp) = left_ty.filter(|t| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char))
            && let Some(rt @ Ty::Dyn(_)) = self.peek(right)
            && !self.prog.peq.iter().chain(&self.prog.pord).any(|&id| matches!(self.prog.sigs[id as usize].params.first(), Some(&Ty::Ref(_, s)) if *s == lp))
        {
            return Err(self.at(expr_start(right), format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(lp), self.prog.tn(rt))));
        }
        // (`*a == Foo` of an `a: &dyn A` with `trait A: PartialEq<Foo>`, or `a == &Foo`: the object's `eq` through its
        // table, `(*a).eq(&Foo)`; `<` and the others by its `partial_cmp`)
        if !assign && is_cmp(op) && let Some(lt @ (Ty::Dyn(_) | Ty::Ref(_, Ty::Dyn(_)))) = left_ty
            && let Some(v) = self.dyn_cmp(e, op, lt, left, right, expected)?
        {
            return Ok(v);
        }
        if !assign && !self.prog.primitive_binary_operators.is_empty()
            && let Some(lhs) = left_ty.filter(|ty| ty.is_int() || ty.is_float() || matches!(ty, Ty::Bool | Ty::Unit | Ty::Array(..))
                || matches!(ty, Ty::Ref(false, t) if t.is_int() || t.is_float() || **t == Ty::Str))
            && let Some(rhs) = self.peek(right)
            && let Some(id) = self.prog.primitive_binary_operator(lhs, rhs, op)
        {
            // A unit receiver has no value register. Evaluate it as the first
            // argument, preserving effects even when the left side returns ().
            if lhs == Ty::Unit {
                return self.call_fn(id, None, &[left, right], None, expected, expr_start(e));
            }
            let (value, ty) = self.expr(left, Some(lhs))?;
            let Some(value) = value else { return Ok((None, Ty::Never)) };
            return self.call_fn(id, Some((value, ty)), &[right], None, expected, expr_start(e));
        }
        // (a number's compound assignment by the program's impl, `impl RemAssign<&BigUint> for u32` (num-bigint):
        // `x %= &b` as its method, `x.rem_assign(&b)`)
        if assign && !self.prog.primitive_binary_operators.is_empty()
            && let Some(lhs) = left_ty.filter(|ty| ty.is_int() || ty.is_float())
            && let Some(rhs) = self.peek(right)
            && self.prog.primitive_binary_operator(lhs, rhs, &format!("{op}=")).is_some()
        {
            let m = match op {
                "+" => "add_assign",
                "-" => "sub_assign",
                "*" => "mul_assign",
                "/" => "div_assign",
                "%" => "rem_assign",
                "&" => "bitand_assign",
                "|" => "bitor_assign",
                "^" => "bitxor_assign",
                "<<" => "shl_assign",
                _ => "shr_assign",
            };
            let method = self.keep_expr(mcall(paren(left), m, vec![right.clone()]));
            self.bk.op_assign_call = method as *const Expr as usize;
            return self.expr(method, expected);
        }
        // Operator overloading (`impl Add for V` / String + &str): `a.add(b)` / `a.add_assign(b)`
        if let Some(Ty::Struct(sid)) = left_ty {
            let (m, trait_name) = match (op, assign) {
                ("+", false) => ("add", Some("Add")),
                ("-", false) => ("sub", Some("Sub")),
                ("*", false) => ("mul", Some("Mul")),
                ("/", false) => ("div", Some("Div")),
                ("%", false) => ("rem", Some("Rem")),
                ("&", false) => ("bitand", Some("BitAnd")),
                ("|", false) => ("bitor", Some("BitOr")),
                ("^", false) => ("bitxor", Some("BitXor")),
                ("<<", false) => ("shl", Some("Shl")),
                (">>", false) => ("shr", Some("Shr")),
                ("+", true) => ("add_assign", None),
                ("-", true) => ("sub_assign", None),
                ("*", true) => ("mul_assign", None),
                ("/", true) => ("div_assign", None),
                ("%", true) => ("rem_assign", None),
                ("&", true) => ("bitand_assign", None),
                ("|", true) => ("bitor_assign", None),
                ("^", true) => ("bitxor_assign", None),
                ("<<", true) => ("shl_assign", None),
                (">>", true) => ("shr_assign", None),
                _ => ("", None),
            };
            let by_bound = trait_name.filter(|_| !self.env.params.is_empty() && self.prog.any_placeholder());
            let has_method = !m.is_empty() && self.prog.std_method(sid, m).is_some();
            if by_bound.is_some() || has_method {
                let method = mcall(paren(left), m, vec![right.clone()]);
                if let Some(trait_name) = by_bound
                    && let Some(call) = self.method_from_where_bound(&method, Some(trait_name))
                {
                    let call = self.keep_expr(call);
                    return self.expr(call, expected);
                }
                if has_method {
                    let method = self.keep_expr(method);
                    // (the operator's trait, not an inherent method of the name: `a + b` with `impl ops::Add for AsciiSet`
                    // beside `impl AsciiSet { const fn add(&self, u8) }` (percent-encoding) is Add's)
                    let tr = trait_name.map(str::to_string).unwrap_or_else(|| {
                        let base = m.strip_suffix("_assign").unwrap_or(m);
                        let cap = match base {
                            "bitand" => "BitAnd".to_string(),
                            "bitor" => "BitOr".to_string(),
                            "bitxor" => "BitXor".to_string(),
                            b => b[..1].to_ascii_uppercase() + &b[1..],
                        };
                        format!("{cap}Assign")
                    });
                    // (only where another method of the name is a candidate too: among the trait's own impls (`Add<usize>` /
                    // `Add<LengthHint>`) the ordinary choice by the operands stays)
                    if self.method_beside_operator(sid, m, &tr) {
                        self.explicit_traits.insert(method as *const Expr as usize, tr);
                    }
                    // A compound assignment reserves its mutable borrow while evaluating the right operand.
                    if assign {
                        self.bk.op_assign_call = method as *const Expr as usize;
                    } else {
                        self.bk.op_call = method as *const Expr as usize;
                    }
                    return self.expr(method, expected);
                }
            }
            // (E0369 / E0368: an arithmetic operator on a struct or enum of the program's that has no impl of its trait:
            // `W(1) + 1`, `a + b` of `a: Wrapper<T>`)
            if matches!(op, "+" | "-" | "*" | "/" | "%") && self.user_code && self.prog.structs[sid as usize].placeholder.is_none() {
                let b = self.prog.base_of(sid);
                let own = self.prog.struct_item.get(b as usize).is_some_and(|&ii| ii < self.prog.prelude_from);
                let tr = match (op, assign) {
                    ("+", false) => "Add",
                    ("-", false) => "Sub",
                    ("*", false) => "Mul",
                    ("/", false) => "Div",
                    ("%", false) => "Rem",
                    ("+", true) => "AddAssign",
                    ("-", true) => "SubAssign",
                    ("*", true) => "MulAssign",
                    ("/", true) => "DivAssign",
                    _ => "RemAssign",
                };
                let lt = Ty::Struct(sid);
                if own && !self.prog.is_closure(b) && self.prog.default_method(sid, m).is_none() && !self.prog.implements(lt, tr) {
                    let msg = if assign {
                        format!("binary assignment operation `{op}=` cannot be applied to type `{}` (E0368)", self.prog.tn(lt))
                    } else {
                        self.cannot_op(op, lt, right)
                    };
                    return Err(self.at(self.op_pos(e), msg));
                }
            }
        }
        // `&a + &b` (`impl Add for &M`): `(&a).__ref_add(&b)`
        if let Some(Ty::Ref(_, Ty::Struct(sid))) = self.peek(left) {
            let m = match (op, assign) {
                ("+", false) => "add",
                ("-", false) => "sub",
                ("*", false) => "mul",
                ("/", false) => "div",
                ("%", false) => "rem",
                ("&", false) => "bitand",
                ("|", false) => "bitor",
                ("^", false) => "bitxor",
                ("<<", false) => "shl",
                (">>", false) => "shr",
                _ => "",
            };
            let rm = format!("__ref_{m}");
            if !m.is_empty() && self.prog.method(*sid, &rm).is_some() {
                let (sid, lt) = (*sid, self.peek(left));
                // A binary operator takes the lhs by value. A shared
                // reference impl cannot implicitly reborrow a mutable lhs.
                if self.user_code && let (Some(t @ Ty::Ref(true, inner)), Some(tr)) = (lt, arithmetic)
                    && self.prog.ref_impls.contains(&(Ty::Ref(false, inner), tr.to_owned()))
                    && !self.prog.ref_impls.contains(&(t, tr.to_owned())) && !self.prog.ref_impl_pat_holds(t, tr)
                {
                    return Err(self.at(self.op_pos(e), self.cannot_op(op, t, right)));
                }
                let ne = mcall(paren(left), &rm, vec![right.clone()]);
                let ne = self.keep_expr(ne);
                let r = self.expr(ne, expected);
                // (E0369 at the operator where a std impl's bound fails: `&a | &b` of `BTreeSet<f64>`, whose
                // `impl BitOr for &BTreeSet<T>` needs `T: Ord`; the bound's error is reported at the receiver `&a`)
                if let Err(msg) = &r
                    && self.user_code
                    && msg.contains("is not satisfied (for `")
                    && let Some(lt) = lt
                    && self.prog.struct_item.get(self.prog.base_of(sid) as usize).is_some_and(|&ii| ii >= self.prog.prelude_from)
                    && super::expr_start(left).line != 0
                    && msg.starts_with(&self.at(super::expr_start(left), String::new()))
                {
                    let show = |t: Ty| crate::traits::hide_default_hasher(&self.prog.tn(t).replace('#', "").replace("__u_", ""));
                    let (l, r) = (show(lt), self.peek(right).map_or("_".to_string(), show));
                    let msg = match op {
                        "+" => format!("cannot add `{r}` to `{l}`"),
                        "-" => format!("cannot subtract `{r}` from `{l}`"),
                        "*" => format!("cannot multiply `{l}` by `{r}`"),
                        "/" => format!("cannot divide `{l}` by `{r}`"),
                        "%" => format!("cannot calculate the remainder of `{l}` divided by `{r}`"),
                        _ => format!("no implementation for `{l} {op} {r}`"),
                    };
                    return Err(self.at(self.op_pos(e), format!("{msg} (E0369)")));
                }
                return r;
            }
            // (`&a == &b` with `impl PartialEq for &X`: that impl's eq, `(&a).eq(&&b)`, not X's fields)
            // (only PartialEq's `eq` for `&X` (another trait's `eq` gets the same name), and both sides `&X`)
            // (among the `__ref_eq` overloads: `impl Other for &X` may come before `impl PartialEq for &X`)
            let rname = format!("{}::__ref_eq", self.prog.structs[self.prog.base_of(*sid) as usize].name);
            let peq_ref = self.prog.method(*sid, "__ref_eq").is_some() && self.trait_candidate(&rname, "PartialEq").is_some();
            if matches!(op, "==" | "!=") && !assign && peq_ref && self.peek(right) == self.peek(left) {
                let call = mcall(paren(left), "eq", vec![Expr::Ref(false, Box::new(paren(right)))]);
                let ne = if op == "!=" { Expr::Unary("!".into(), Box::new(Expr::Paren(Box::new(call))), Default::default()) } else { call };
                let ne = self.keep_expr(ne);
                // (the call is PartialEq's eq, whichever trait's `eq` the type has first)
                let call_at = match ne {
                    Expr::Unary(_, i, _) => match &**i {
                        Expr::Paren(c) => &**c as *const Expr as usize,
                        c => c as *const Expr as usize,
                    },
                    c => c as *const Expr as usize,
                };
                self.explicit_traits.insert(call_at, "PartialEq".to_string());
                return self.expr(ne, expected);
            }
        }
        // Compound assignment a op= b
        let compound = match op {
            "+" | "-" | "*" | "/" | "%" | "^" | "&" | "|" | "<<" | ">>" if assign => Some(op),
            _ => None,
        };
        if let Some(op) = compound {
            // (for primitive operands the right side is evaluated first, then the place on the left (as rustc does:
            // `{ log(L); x }.0 += { log(R); 0 }` logs R, L))
            // (in a generic fn, `x += y` with x of a type parameter is a call of `add_assign` (left first), even when
            // the instance's type is primitive. So is one of an associated type of it, `v[0] += 1` of a `v: &mut
            // [T::Item]`, unless its bounds say which type that is)
            // (a left side whose type is not known ahead (`(*r.borrow_mut()).y`) is placed first: its type is the
            // hint for a literal on the right. One of only a variable and fields has no effects: placing it first is
            // not observable, and needs no type lookup ahead)
            let mut root = strip_paren(left);
            let mut plain = true;
            while let Expr::Field(x, _, _) | Expr::Index(x, _, _) = root {
                plain &= matches!(root, Expr::Field(..));
                root = strip_paren(x);
            }
            plain &= matches!(root, Expr::Path(..));
            // (`n += &m` is a call of `add_assign` (left first))
            let first = self.value_goes_first(left, right) && !matches!(self.peek(right), Some(Ty::Ref(..)));
            let lt0 = if plain && !first { None } else { self.peek(left) };
            let generic = !self.env.params.is_empty() && lt0.is_some_and(|t| self.opaque_place(left, op, t));
            let mut lhs = None;
            let simple = matches!(root, Expr::Path(..) | Expr::Block(..)) && (first || super::assign::only_read(right));
            if receiver_first || generic || lt0.is_none() || !first && (plain || !simple) {
                let pm = std::mem::replace(&mut self.bk.place_mut, true);
                let p = self.place(left);
                self.bk.place_mut = pm;
                lhs = Some(p?);
            }
            let lt1 = lhs.map(|p| p.ty()).or(lt0);
            let rhint = if matches!(op, "<<" | ">>") { self.peek(right) } else { lt1 };
            let temps = self.bk.call_temps.len();
            if receiver_first && self.bk_on() {
                // Reserve the receiver while evaluating the argument. Reads such as `x.add_assign(x)` are allowed.
                let ev = self.bk_recv_ev(left, Ty::Ref(false, intern(Ty::Unit)), false);
                if let Some(borrowck::Ev::Acc(_, borrowck::Acc::Borrow(loan), _)) = &ev {
                    self.bk_call_temp(&[borrowck::Src::Loan(*loan)], true);
                }
                self.bk_push(ev);
            }
            // (a literal takes the place's type, whatever type inference recorded for it: `c[0] *= 10` with c a
            // chunk whose element type inference did not reach)
            let r = self.expr(right, rhint.or(lt1));
            if receiver_first {
                self.bk_call_temps_end(temps);
            }
            let (r, rt) = r.map_err(|m| self.int_float_op(e, right, m))?;
            let p = match lhs {
                Some(p) => p,
                None => {
                    let pm = std::mem::replace(&mut self.bk.place_mut, true);
                    let p = self.place(left);
                    self.bk.place_mut = pm;
                    p?
                }
            };
            let t = p.ty();
            // (an unsuffixed literal takes the place's type, which type inference may not have reached: `c[0] *= 10`
            // with c a chunk of a `[u8]`)
            let (r, rt) = match strip_paren(right) {
                Expr::Lit(text, _) if rt != t && (t.is_int() || t.is_float()) && rt.is_int() && !matches!(op, "<<" | ">>") && text.bytes().all(|c| c.is_ascii_digit() || c == b'_') => self.lit(text, Some(t))?,
                _ => (r, rt),
            };
            let Some(mut r) = r else {
                return Ok((None, Ty::Never));
            };
            let (l, _) = self.read(p);
            // `acc += x` (x: &i32 / &f32): a reference to a number becomes its value (as core's `AddAssign<&i32>`)
            let mut rt = rt;
            while let Ty::Ref(_, i) = rt {
                if !(i.is_int() || i.is_float() || matches!(i, Ty::Ref(..))) || rt.is_fat() {
                    break;
                }
                r = self.b.ins().load(clif_ty(*i).unwrap_or(PTR), mf(), r, 0);
                rt = *i;
            }
            let Some(l) = l else {
                return err(SP, "unsupported operand");
            };
            let v = self.arith(e, op, l, t, r, rt)?;
            self.write(p, Some(v));
            return Ok((None, Ty::Unit));
        }

        let is_shift = matches!(op, "<<" | ">>");
        let hint = if is_cmp(op) {
            // A comparison of Options has the same element type on both sides.
            // Use a typed place to constrain an unwritten Some type argument.
            if let Some(Ty::Struct(left_id)) = left_ty
                && self.std_struct_name(left_id) == "Option"
                && let Expr::Call(callee, _) = strip_paren(left)
                && matches!(strip_paren(callee), Expr::Path(None, path) if is_ident(path, "Some"))
                && is_place_expr(right)
                && let Some(right @ Ty::Struct(right_id)) = self.peek_syn(right)
                && self.prog.base_of(left_id) == self.prog.base_of(right_id)
            {
                Some(right)
            } else {
                left_ty.or_else(|| self.peek(right))
            }
        } else if is_shift {
            self.peek(left).or(expected)
        } else {
            self.peek(left).or_else(|| self.peek(right)).or(expected)
        };
        // A comparison compares by reference and does not move (temporaries are owned until the end of the statement)
        let cmp = is_cmp(op);
        // `x * 10` (x: &i64): the literal's type is the reference's pointee
        let deref_num = |t: Option<Ty>| match t {
            Some(Ty::Ref(_, i)) if i.is_int() || i.is_float() => Some(*i),
            t => t,
        };
        let hint = deref_num(hint);
        // The inference record can contain the default i32 if it missed a call's
        // signature. Its known integer parameter still determines bare operands.
        let hint = if hint == Some(Ty::I32)
            && expected.is_some_and(|ty| ty.is_int() && ty != Ty::I32)
            && unsuffixed_integer_expression(e, 16)
        {
            expected
        } else {
            hint
        };
        // An unsuffixed left operand's f64 is only the default. A written f32 on the right, or an f32
        // result with two unsuffixed literals, determines the type even when the expression was reparsed.
        let hint = if hint == Some(Ty::F64) && !is_shift && super::p2_call::is_float_lit(left)
            && (deref_num(self.peek(right)) == Some(Ty::F32)
                || (!cmp && expected == Some(Ty::F32) && super::p2_call::is_float_lit(right)))
        {
            Some(Ty::F32)
        } else {
            hint
        };
        let (l, lt) = self.operand(left, hint, cmp).map_err(|m| self.int_float_op(e, left, m))?;
        let Some(mut l) = l else {
            // (a `()` has no value either, but it does not diverge: `() + 1` has no `Add` (E0369))
            if lt == Ty::Unit && self.user_code && !cmp {
                return Err(self.at(self.op_pos(e), self.cannot_op(op, lt, right)));
            }
            return Ok((None, Ty::Never));
        };
        // (E0369: `X == X` for a struct of the program that is not PartialEq (`<` and the others: PartialOrd), also as an
        // element of an array, a slice, a tuple or behind a reference)
        if cmp && !assign && self.user_code && !lt.is_int() && self.lacks_cmp(lt, &|| self.peek(right), if op == "==" || op == "!=" { "PartialEq" } else { "PartialOrd" }, 0) {
            let pos = if let Expr::Binary(_, _, _, sp) = e { sp.start } else { SP };
            let message = format!("binary operation `{op}` cannot be applied to type `{}`", self.prog.tn(lt));
            if self.prog.holds_placeholder(lt, 0) {
                return Err(self.at(pos, format!("{message} {RIGID_OPERATOR}")));
            }
            return err(pos, format!("{message} (E0369)"));
        }
        // (a fat raw pointer's pair, copied before the right side runs: `p == { p = q; p }` compares the old p)
        if lt.is_fat() && matches!(lt, Ty::Ptr(..)) {
            let tmp = self.temp(lt);
            self.copy(tmp, l, lt);
            l = tmp;
        }
        let rhint = if is_shift { self.peek(right) } else { deref_num(Some(lt)) };
        // A literal on the right can use the type from PartialOrd<R> or PartialEq<R>.
        let rhint = match op {
            "<" | "<=" | ">" | ">=" => self.rhs_hint_from_impls(&self.prog.pord, lt, right)
                .or_else(|| match lt {
                    Ty::Struct(id) => self.prog.structs[id as usize].placeholder.as_deref()
                        .and_then(|bounds| self.placeholder_order_rhs(bounds, None)),
                    _ => None,
                })
                .or(rhint),
            "==" | "!=" if !self.prog.peq.is_empty()
                && let Some(rt) = self.peek(right)
                && self.prog.cross_instance_eq(lt, rt) => Some(rt),
            "==" | "!=" => self.rhs_hint_from_impls(&self.prog.peq, lt, right).or(rhint),
            _ => rhint,
        };
        // (string / byte string literals keep their own type (`v == b"crate"`: v's Vec<u8> is not the expected type))
        let lit_str = matches!(strip_paren(right), Expr::Lit(t, _) if matches!(lit::lit(t), Some(Lit::ByteStr(_) | Lit::Str(_))));
        let rhint = match (op, lt) {
            ("==" | "!=", Ty::Ref(_, Ty::Array(element, _))) => self.peek(right)
                .filter(|t| matches!(t, Ty::Ref(_, Ty::Slice(rhs)) if element == rhs)).or(rhint),
            _ => rhint,
        };
        let rhint = if lit_str && matches!(self.strip_refs(lt), Ty::Struct(_)) { None } else { rhint.or(Some(lt)) };
        // Macro expansion can copy the operand away from its inference record.
        let rhint = if matches!(op, "==" | "!=")
            && matches!(strip_paren(right), Expr::Array(items) if items.is_empty())
            && let Ty::Slice(element) = self.strip_refs(lt)
            && (self.prog.unique_scalar_eq_rhs(*element)
                // A derived equality on a concrete ADT also fixes the
                // element type, unless another RHS could be selected.
                || matches!(*element, Ty::Struct(sid)
                    if self.prog.derived.get(&self.prog.base_of(sid)).is_some_and(|d| d.iter().any(|tr| tr == "PartialEq"))
                    && !self.prog.has_param(*element)
                    && !self.prog.peq.iter().any(|&id| {
                        let sig = &self.prog.sigs[id as usize];
                        let [Ty::Ref(_, lhs), Ty::Ref(_, rhs)] = sig.params.as_slice() else { return false };
                        lhs != rhs && self.prog.match_ty_exact(**lhs, *element, &mut vec![None; sig.generics.len()])
                    })))
        {
            Some(Ty::Array(element, 0))
        } else {
            rhint
        };
        let (r, rt) = self.operand(right, rhint, cmp).map_err(|m| self.int_float_op(e, right, m))?;
        let Some(r) = r else {
            // (`1 + x` with `x: ()`: not a value that diverges, one that no number adds (E0277), or compares with (E0308))
            if rt == Ty::Unit && lt != Ty::Unit && self.user_code {
                if cmp {
                    return err(self.op_pos(e), format!("mismatched types: expected `{}`, found `()`", self.prog.tn(lt)));
                }
                return Err(self.at(self.op_pos(e), self.cannot_op(op, lt, right).replace("(E0369)", "(E0277)")));
            }
            return Ok((None, Ty::Never));
        };

        // An explicit PartialEq implementation is still a method call
        // in a constant expression, even when both operands are unit structs.
        if self.user_code && (self.const_fn || self.const_initializer) && matches!(op, "==" | "!=")
            && matches!(lt, Ty::Struct(_)) && self.prog.trait_fn_for("PartialEq", "eq", lt).is_some_and(|id| {
                let sig = &self.prog.sigs[id as usize];
                !sig.is_const && !sig.is_generic()
                    && matches!(sig.params.as_slice(), [Ty::Ref(_, a), Ty::Ref(_, b)] if **a == lt && **b == rt)
            })
        {
            return err(self.op_pos(e), NON_CONST_REF_EQ);
        }

        // A placeholder check can assume a comparison from its where clause. Compare the full operand types
        // before the built-in string comparison follows any references or dereferences.
        if matches!(op, "==" | "!=")
            && let Some(bounds) = self.prog.fn_ref_eq_hr.get(&self.root)
            && (self.prog.holds_placeholder(lt, 0) || self.prog.holds_placeholder(rt, 0))
            && bounds.iter().any(|&(left, right)| {
                let arguments = &self.rg.inst_args;
                self.prog.subst(left, arguments) == lt && self.prog.subst(right, arguments) == rt
            })
        {
            if self.user_code && (self.const_fn || self.const_initializer) {
                return err(self.op_pos(e), NON_CONST_REF_EQ);
            }
            return Ok((Some(self.b.ins().iconst(types::I8, 0)), Ty::Bool));
        }

        // An unsized place has the representation of its address, but its trait
        // impl is selected for the place's type. In particular, a forwarding
        // PartialEq<&str> impl can compare against *other to call PartialEq<str>.
        if matches!(op, "==" | "!=") {
            let operand_ty = |expr: &Expr, lowered: Ty| match lowered {
                Ty::Ref(_, inner @ (Ty::Str | Ty::Slice(_))) if self.peek(strip_paren(expr)) == Some(*inner) => *inner,
                _ => lowered,
            };
            let (left_ty, right_ty) = (operand_ty(left, lt), operand_ty(right, rt));
            // A written PartialEq::ne overrides the default negation of eq.
            if op == "!=" && let Some(methods) = self.prog.fns_named("ne") {
                let candidates: Vec<_> = methods.iter().copied().filter(|&id| {
                    let sig = &self.prog.sigs[id as usize];
                    sig.impl_trait.as_deref().is_some_and(|tr| tr.split('<').next().unwrap_or(tr).rsplit("::").next() == Some("PartialEq"))
                        && self.prog.item_of[id as usize].is_some_and(|i| i < self.prog.prelude_from)
                }).collect();
                if !candidates.is_empty() && let Some(v) = self.trait_bin(&candidates, l, left_ty, r, right_ty, SP)? {
                    return Ok(v);
                }
            }
            if (left_ty != lt || right_ty != rt) && left_ty != right_ty
                && let Some(equal) = self.trait_eq(l, left_ty, r, right_ty, SP)?
            {
                let value = if op == "!=" { self.b.ins().bxor_imm_u(equal, 1) } else { equal };
                return Ok((Some(value), Ty::Bool));
            }
        }

        // `String == &str` / `&str == String`: compares with the String as a &str
        let (mut l, mut lt, mut r, mut rt) = (l, lt, r, rt);
        // (an unsized struct behind a reference's deref beside one a `Deref` impl gave, `*s.name() == *owned` with
        // `owned: EbcdicString: Deref<Target = EbcdicStr>` (object's goff): both are the pair of the same place, compared
        // as the struct)
        if cmp {
            match (lt, rt) {
                (t, Ty::Ref(_, i)) if t.is_dst_struct() && *i == t => rt = t,
                (Ty::Ref(_, i), t) if t.is_dst_struct() && *i == t => lt = t,
                _ => {}
            }
        }
        // `i32 + &i32` and so on: a reference to an integer becomes its value first (as core's `impl Add<&i32> for i32`)
        if let (Ty::Ref(_, a), Ty::Ref(_, c)) = (lt, rt) {
            if a == c && (a.is_int() || a.is_float() || matches!(a, Ty::Char | Ty::Bool)) && !is_shift {
                let ct = clif_ty(*a).unwrap();
                l = self.load_scalar(*a, ct, l, 0);
                r = self.load_scalar(*a, ct, r, 0);
                lt = *a;
                rt = *a;
            }
        }
        // (`a == b` with `a: &i32, b: i32`: no `PartialEq<i32>` for `&i32`, nor `PartialOrd` (E0277); `+` and the others
        // have their `&i32 + i32` impls)
        if cmp && self.user_code {
            let num = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Char | Ty::Bool);
            let one_ref = match (lt, rt) {
                (Ty::Ref(_, Ty::Array(..)), Ty::Array(..)) | (Ty::Array(..), Ty::Ref(_, Ty::Array(..))) => true,
                (Ty::Ref(_, i), t) | (t, Ty::Ref(_, i)) => *i == t && num(t),
                _ => false,
            };
            if one_ref {
                return Err(self.at(self.op_pos(e), format!("can't compare `{}` with `{}` (E0277)", self.prog.tn(lt), self.prog.tn(rt))));
            }
        }
        if !matches!(op, "==" | "!=") || !lt.is_agg() {
            if let (true, Ty::Ref(_, i)) = (lt.is_int() || lt.is_float(), rt) {
                if *i == lt {
                    r = self.b.ins().load(clif_ty(lt).unwrap(), mf(), r, 0);
                    rt = lt;
                }
            } else if let (Ty::Ref(_, i), true) = (lt, rt.is_int() || rt.is_float()) {
                if *i == rt && !is_shift {
                    l = self.b.ins().load(clif_ty(rt).unwrap(), mf(), l, 0);
                    lt = rt;
                }
            }
        }
        // (the two sides of a shift may differ in type: `&u8 >> 4` / `x << &n`)
        if is_shift {
            if let Ty::Ref(_, i) = lt {
                if i.is_int() {
                    l = self.b.ins().load(clif_ty(*i).unwrap(), mf(), l, 0);
                    lt = *i;
                }
            }
            if let Ty::Ref(_, i) = rt {
                if i.is_int() {
                    r = self.b.ins().load(clif_ty(*i).unwrap(), mf(), r, 0);
                    rt = *i;
                }
            }
        }
        let str_ref = Ty::Ref(false, intern(Ty::Str));
        if matches!(op, "==" | "!=") && lt != rt {
            // PartialEq forwards a shared reference on each side of
            // String == &str. The String's address and the str pair are
            // already the representations needed by the text comparison.
            if let (Ty::Ref(false, a), Ty::Ref(false, b)) = (lt, rt)
                && matches!((*a, *b), (Ty::Struct(id), t) | (t, Ty::Struct(id))
                    if t == str_ref && self.std_struct_name(id) == "String")
            {
                lt = *a;
                rt = *b;
            }
            // (`&String == &str` / `&&str == &str` too: after removing the reference)
            if let (Ty::Ref(_, Ty::Struct(_) | Ty::Ref(..)), true) = (lt, rt == str_ref) {
                if let Ty::Ref(_, i) = lt {
                    // (a `&String` value is the String's place itself. `&&T` reads one level. `&&str` is represented as `&str`)
                    if matches!(i, Ty::Ref(..)) && !i.is_fat() {
                        l = self.load_pointer_word(l, 0);
                    }
                    lt = *i;
                }
            } else if let (true, Ty::Ref(_, Ty::Struct(_) | Ty::Ref(..))) = (lt == str_ref, rt) {
                if let Ty::Ref(_, i) = rt {
                    // (a `&String` value is the String's place itself. `&&T` reads one level. `&&str` is represented as `&str`)
                    if matches!(i, Ty::Ref(..)) && !i.is_fat() {
                        r = self.load_pointer_word(r, 0);
                    }
                    rt = *i;
                }
            }
            if let (Ty::Struct(sid), true) = (lt, rt == str_ref) {
                if let Some((f, ft)) = self.deref_to_slice(l, sid, false) {
                    l = f;
                    lt = ft;
                }
            } else if let (true, Ty::Struct(sid)) = (lt == str_ref, rt) {
                if let Some((f, ft)) = self.deref_to_slice(r, sid, false) {
                    r = f;
                    rt = ft;
                }
            } else {
                // String and Cow<str> compare by text, including through shared references.
                let pair = match (lt, rt) {
                    (Ty::Struct(a), Ty::Struct(b)) => Some((a, b)),
                    (Ty::Ref(false, Ty::Struct(a)), Ty::Ref(false, Ty::Struct(b))) => Some((*a, *b)),
                    _ => None,
                };
                if let Some((a, b)) = pair
                    && matches!((self.std_struct_name(a), self.std_struct_name(b)), ("__CowStr", "String") | ("String", "__CowStr"))
                {
                    if let (Some((f, ft)), Some((g, gt))) = (self.deref_to_slice(l, a, false), self.deref_to_slice(r, b, false)) {
                        l = f;
                        lt = ft;
                        r = g;
                        rt = gt;
                    }
                }
            }
        }
        // (fat raw pointers `*const [T]` / `*const dyn Tr`: their values, the data word then the metadata word, not the
        // addresses of the pairs that hold them)
        if lt.is_fat() && matches!(lt, Ty::Ptr(..)) && lt == rt && is_cmp(op) {
            // (pointers cannot be compared in a `const fn`, as below for thin ones)
            if self.user_code && (self.const_fn || self.const_initializer) {
                let pos = if let Expr::Binary(_, _, _, sp) = e { sp.start } else { SP };
                return err(pos, "pointers cannot be reliably compared during const eval");
            }
            let v = match op {
                "==" | "!=" => {
                    let (pa, pb) = (self.load_pointer_word(l, 0), self.load_pointer_word(r, 0));
                    let (ma, mb) = (self.load_fat_metadata(l, 0), self.load_fat_metadata(r, 0));
                    let cc = if op == "==" { IntCC::Equal } else { IntCC::NotEqual };
                    let d = self.b.ins().icmp(cc, pa, pb);
                    let m = self.b.ins().icmp(cc, ma, mb);
                    if op == "==" { self.b.ins().band(d, m) } else { self.b.ins().bor(d, m) }
                }
                "<" | "<=" => self.raw_ptr_less(l, r, lt, op == "<="),
                _ => self.raw_ptr_less(r, l, lt, op == ">="),
            };
            return Ok((Some(v), Ty::Bool));
        }
        // `<` / `<=` / `>` / `>=` of different types: partial_cmp of `impl PartialOrd<R> for S` (None makes all false)
        if matches!(op, "<" | "<=" | ">" | ">=") && lt != rt {
            let cands = self.prog.pord.clone();
            if let Some((v, t)) = self.trait_bin(&cands, l, lt, r, rt, SP)? {
                let (c, _) = self.call_named("__exr_pord_code", vec![Ty::Unit], &[(v.unwrap(), Ty::Ref(false, intern(t)))], SP)?;
                let c = c.unwrap();
                let e = self.ord_code_test(c, op);
                return Ok((Some(e), Ty::Bool));
            }
            if let Ty::Struct(id) = lt
                && let Some(bounds) = self.prog.structs[id as usize].placeholder.as_deref()
                && self.placeholder_order_rhs(bounds, Some(rt)).is_some()
            {
                // Generic bodies checked with placeholders are never executed.
                return Ok((Some(self.b.ins().iconst(types::I8, 0)), Ty::Bool));
            }
        }
        // Ordering of `&str` / `String`: the prelude's __exr_str_cmp
        if matches!(op, "<" | "<=" | ">" | ">=") && self.prog.index.contains_key("__exr_str_cmp") {
            let str_ref = Ty::Ref(false, intern(Ty::Str));
            let as_str = |this: &mut Self, v: Value, t: Ty| -> Option<Value> {
                match t {
                    Ty::Ref(_, Ty::Str) => Some(v),
                    Ty::Struct(sid) => this.deref_to_slice(v, sid, false).filter(|(_, ft)| *ft == str_ref).map(|f| f.0),
                    Ty::Ref(_, Ty::Struct(sid)) => this.deref_to_slice(v, *sid, false).filter(|(_, ft)| *ft == str_ref).map(|f| f.0),
                    _ => None,
                }
            };
            if let (Some(x), Some(y)) = (as_str(self, l, lt), as_str(self, r, rt)) {
                let (c, _) = self.call_named("__exr_str_cmp", vec![Ty::Unit], &[(x, str_ref), (y, str_ref)], SP)?;
                let cc = match op {
                    "<" => IntCC::SignedLessThan,
                    "<=" => IntCC::SignedLessThanOrEqual,
                    ">" => IntCC::SignedGreaterThan,
                    _ => IntCC::SignedGreaterThanOrEqual,
                };
                return Ok((Some(self.b.ins().icmp_imm_s(cc, c.unwrap(), 0)), Ty::Bool));
            }
        }
        // Ordering of tuples, structs, enums, arrays, slices, Vecs and so on: per-type glue (__exr_cmp)
        if matches!(op, "<" | "<=" | ">" | ">=") && !(lt.is_int() || lt.is_float() || matches!(lt, Ty::Bool | Ty::Char)) {
            self.same(SP, rt, lt)?;
            let (la, t) = self.ord_addr(l, lt);
            let (ra, _) = self.ord_addr(r, rt);
            // A hand-written partial_cmp (no cmp): None makes all of them false
            if let Ty::Struct(sid) = t {
                // Explicit PartialOrd<Rhs> impls live in the operator table
                // even when Self and Rhs become equal after substitution.
                if !self.prog.pord.is_empty() && self.prog.index.contains_key("__exr_pord_code") {
                    let ids: Vec<_> = self.prog.cmp_impls_with_itself(sid, t, "PartialOrd").into_iter().map(|(id, _)| id).collect();
                    if !ids.is_empty() && let Some((v, ret)) = self.trait_bin(&ids, la, t, ra, t, SP)? {
                        let (c, _) = self.call_named("__exr_pord_code", vec![Ty::Unit], &[(v.unwrap(), Ty::Ref(false, intern(ret)))], SP)?;
                        return Ok((Some(self.ord_code_test(c.unwrap(), op)), Ty::Bool));
                    }
                }
                if !self.prog.is_tuple(self.prog.base_of(sid))
                    && self.prog.std_method(sid, "partial_cmp").is_some()
                    && self.prog.std_method(sid, "cmp").is_none()
                    && self.prog.index.contains_key("__exr_pord_code")
                {
                    let rr = Ty::Ref(false, intern(t));
                    self.scopes.push(vec![]);
                    self.bind("__exr_ca".into(), rr, Some(la));
                    self.bind("__exr_cb".into(), rr, Some(ra));
                    let ne = crate::parse::parse_expr("__exr_pord_code::<()>(&__exr_ca.partial_cmp(__exr_cb))")?;
                    let ne = self.keep_expr(ne);
                    self.keep_comparison_to_std(ne, t);
                    let (c, _) = self.expr(ne, Some(Ty::I32))?;
                    self.scopes.pop();
                    let e = self.ord_code_test(c.unwrap(), op);
                    return Ok((Some(e), Ty::Bool));
                }
            }
            // (-1 / 0 / 1, or 2 for unordered (a NaN inside))
            let c = self.cmp_call(la, ra, t)?;
            let e = self.ord_code_test(c, op);
            return Ok((Some(e), Ty::Bool));
        }
        // (`v == b"crate"` / `&v == b"x"` (v: Vec<u8>): peeled to `Vec<T> == [T; N]`, same value (the place's address))
        if matches!(op, "==" | "!=") && lt != rt {
            let is_vec = |this: &Self, t: Ty| matches!(t, Ty::Struct(sid) if this.vec_fields(sid).is_some());
            let peel = |this: &Self, t: Ty| match t {
                Ty::Ref(_, i @ (Ty::Array(..) | Ty::Struct(_))) if i.is_agg() && (matches!(i, Ty::Array(..)) || is_vec(this, *i)) => *i,
                t => t,
            };
            let (pl, pr) = (peel(self, lt), peel(self, rt));
            if (is_vec(self, pl) && matches!(pr, Ty::Array(..))) || (is_vec(self, pr) && matches!(pl, Ty::Array(..))) {
                lt = pl;
                rt = pr;
            }
        }
        // (two sequences whose elements no impl compares, `v == w` of a `Vec<i32>` and a `Vec<&str>` or a VecDeque and a
        // Vec: std's impls ask `T: PartialEq<U>` of the elements, E0277 at the comparison. Of primitives and `&str`, two
        // different ones never compare)
        if matches!(op, "==" | "!=") && lt != rt && self.user_code {
            let element = |this: &Self, t: Ty| -> Option<Ty> {
                let t = if let Ty::Ref(_, i) = t { *i } else { t };
                match t {
                    Ty::Array(e, _) | Ty::Slice(e) => Some(*e),
                    Ty::Struct(sid) => {
                        let base = this.prog.base_of(sid);
                        let std_seq = this.prog.struct_item.get(base as usize).is_some_and(|&item| item >= this.prog.prelude_from)
                            && matches!(this.prog.structs[base as usize].name.as_str(), "Vec" | "VecDeque");
                        std_seq.then(|| this.prog.structs[sid as usize].args.first().copied()).flatten()
                    }
                    _ => None,
                }
            };
            let primitive = |t: Ty| t.is_int() || t.is_float() || matches!(t, Ty::Bool | Ty::Char | Ty::Str | Ty::Ref(false, Ty::Str));
            if let (Some(x), Some(y)) = (element(self, lt), element(self, rt))
                && x != y && primitive(x) && primitive(y)
            {
                return Err(self.at(self.op_pos(e), format!("can't compare `{}` with `{}` (E0277)", self.prog.tn(x), self.prog.tn(y))));
            }
        }
        // Mixed-type `==` / `!=`: calls eq of a PartialEq impl for the right type (`impl PartialEq<[T; N]> for Vec<T>`)
        if matches!(op, "==" | "!=") && lt != rt {
            if let Some(e) = self.trait_eq(l, lt, r, rt, SP)? {
                let e = if op == "!=" { self.b.ins().bxor_imm_u(e, 1) } else { e };
                return Ok((Some(e), Ty::Bool));
            }
            // (a placeholder instance's (zustc check of a generic fn nothing instantiates), the comparison a bound
            // gives: `T: PartialEq<U>` of the placeholder itself, or a where clause of the fn on the other side,
            // `Ident: PartialEq<I>` (syn's `Path::is_ident`). It holds whatever the parameters are; the instance is
            // not called)
            if self.ph_cmp_bound(lt, rt, "PartialEq") {
                return Ok((Some(self.b.ins().iconst(types::I8, 0)), Ty::Bool));
            }
            // An array reference and a slice reference compare the lengths and elements.
            let slice = match (lt, rt) {
                (Ty::Ref(_, Ty::Array(a, n)), Ty::Ref(_, Ty::Slice(b))) if a == b => {
                    l = self.make_fat(l, *n as i64);
                    Some(Ty::Ref(false, intern(Ty::Slice(a))))
                }
                (Ty::Ref(_, Ty::Slice(a)), Ty::Ref(_, Ty::Array(b, n))) if a == b => {
                    r = self.make_fat(r, *n as i64);
                    Some(Ty::Ref(false, intern(Ty::Slice(a))))
                }
                _ => None,
            };
            if let Some(t) = slice {
                let equal = self.eq_at(l, r, t, SP)?;
                let v = if op == "!=" { self.b.ins().bxor_imm_u(equal, 1) } else { equal };
                return Ok((Some(v), Ty::Bool));
            }
        }
        // (`&mut a == &b`: std's `impl PartialEq<&B> for &mut A` compares what they point at, as two shared references)
        if is_cmp(op) {
            if let (Ty::Ref(ml, a), Ty::Ref(mr, b)) = (lt, rt) && ml != mr && a == b {
                lt = Ty::Ref(false, a);
                rt = lt;
            }
        }
        // `&a == &b` (a, b structs and so on): peel the references and compare the contents
        // `&&str == &&str` / `&&[T] == &&[T]`: a `&&str` value is where the `&str` is (= a `&str` value): peel the type
        while let (true, Ty::Ref(_, i)) = (lt == rt, lt) {
            if !i.is_fat() {
                break;
            }
            lt = *i;
            rt = *i;
        }
        if matches!(op, "==" | "!=") && lt == rt && matches!(lt, Ty::Ref(..)) {
            let (mut l, mut r, mut t) = (l, r, lt);
            while let Ty::Ref(_, i) = t {
                // At the last step of `&&&str`, the address already points to
                // the wide pair. Compare that aggregate just like a struct.
                if !matches!(i, Ty::Ref(..)) && !i.is_agg() {
                    break;
                }
                if !i.is_agg() {
                    l = self.load_pointer_word(l, 0);
                    r = self.load_pointer_word(r, 0);
                }
                t = *i;
            }
            if t.is_agg() {
                let e = self.agg_eq(l, r, t, SP)?;
                let e = if op == "!=" { self.b.ins().bxor_imm_u(e, 1) } else { e };
                return Ok((Some(e), Ty::Bool));
            }
        }
        // `&&u32 == &&u32` / `&x < &y`: follow the references and compare the scalars
        let (mut l, mut r) = (l, r);
        if is_cmp(op) && lt == rt {
            let mut base = lt;
            while let Ty::Ref(_, i) = base {
                base = *i;
            }
            if base != lt && !base.is_agg() && !base.is_fat() && (base.is_int() || base.is_float() || matches!(base, Ty::Bool | Ty::Char | Ty::Fn(_) | Ty::Ptr(..))) {
                while let Ty::Ref(_, i) = lt {
                    let ct = if matches!(i, Ty::Ref(..)) { PTR } else { clif_ty(*i).unwrap() };
                    l = self.load_scalar(*i, ct, l, 0);
                    r = self.load_scalar(*i, ct, r, 0);
                    lt = *i;
                }
                rt = lt;
            }
        }
        if is_cmp(op) {
            // (a `*mut T` or a reference compared with a `*const T`: coerced to it, `c_p == m_p`, `c_p == &x`)
            if !rt.is_fat() && matches!(lt, Ty::Ptr(..)) && super::raw_ptr_coerces(rt, lt) {
                rt = lt;
            }
            self.same(SP, rt, lt)?;
            // Aggregate == / !=: a hand-written eq if there is one, else a structural comparison (as derive(PartialEq))
            if matches!(op, "==" | "!=") && lt.is_agg() {
                let e = self.agg_eq(l, r, lt, SP)?;
                let e = if op == "!=" { self.b.ins().bxor_imm_u(e, 1) } else { e };
                return Ok((Some(e), Ty::Bool));
            }
            // Float comparison (NaN is false for == / < and so on, true for !=)
            if lt.is_float() {
                let cc = match op {
                    "==" => FloatCC::Equal,
                    "!=" => FloatCC::NotEqual,
                    "<" => FloatCC::LessThan,
                    "<=" => FloatCC::LessThanOrEqual,
                    ">" => FloatCC::GreaterThan,
                    _ => FloatCC::GreaterThanOrEqual,
                };
                return Ok((Some(self.b.ins().fcmp(cc, l, r)), Ty::Bool));
            }
            // (`Box<T>`: the values it points to are compared)
            if let Ty::Box(i) = lt {
                if !lt.is_fat() {
                    if matches!(op, "==" | "!=") {
                        let e = self.eq_at(l, r, lt, SP)?;
                        let e = if op == "!=" { self.b.ins().bxor_imm_u(e, 1) } else { e };
                        return Ok((Some(e), Ty::Bool));
                    }
                    let c = self.cmp_call(l, r, *i)?;
                    let e = self.ord_code_test(c, op);
                    return Ok((Some(e), Ty::Bool));
                }
            }
            // (`&Box<T>` == / !=, syn's gen/eq.rs `self1 == other1` of `ReturnType::Type(_, self1)`: through the
            // reference to the Box, to the values it points to)
            if let (Ty::Ref(_, b @ Ty::Box(_)), "==" | "!=") = (lt, op) {
                if !lt.is_fat() && !b.is_fat() {
                    let e = self.eq_at(l, r, lt, SP)?;
                    let e = if op == "!=" { self.b.ins().bxor_imm_u(e, 1) } else { e };
                    return Ok((Some(e), Ty::Bool));
                }
            }
            // (pointers cannot be compared in a `const fn`: their addresses are not known during const eval)
            if matches!(lt, Ty::Ptr(..) | Ty::Fn(_)) && self.user_code && (self.const_fn || self.const_initializer) {
                let pos = if let Expr::Binary(_, _, _, sp) = e { sp.start } else { SP };
                return err(pos, "pointers cannot be reliably compared during const eval");
            }
            if !(lt.is_int() || matches!(lt, Ty::Bool | Ty::Char | Ty::Ptr(..) | Ty::Fn(_))) {
                return err(SP, format!("comparison of `{}` is not supported", self.prog.tn(lt)));
            }
            let s = lt.signed();
            let cc = match op {
                "==" => IntCC::Equal,
                "!=" => IntCC::NotEqual,
                "<" if s => IntCC::SignedLessThan,
                "<" => IntCC::UnsignedLessThan,
                "<=" if s => IntCC::SignedLessThanOrEqual,
                "<=" => IntCC::UnsignedLessThanOrEqual,
                ">" if s => IntCC::SignedGreaterThan,
                ">" => IntCC::UnsignedGreaterThan,
                ">=" if s => IntCC::SignedGreaterThanOrEqual,
                ">=" => IntCC::UnsignedGreaterThanOrEqual,
                _ => unreachable!(),
            };
            return Ok((Some(self.b.ins().icmp(cc, l, r)), Ty::Bool));
        }
        let v = self.arith(e, op, l, lt, r, rt)?;
        Ok((Some(v), lt))
    }

    /// `l op r` (a comparison) with l an object, or a reference to one: by an impl of the trait for the object's type
    /// (`impl PartialEq for dyn Foo`), `(*a).eq(&b)`; by std's PartialEq / PartialOrd among its trait's supertraits with
    /// another right-hand side (`trait A: PartialEq<Foo>`), `(*a).eq(&Foo)` through its table. `<` and the others by
    /// `partial_cmp`. With neither, E0369 (rustc's, `dyn A` has no impl of its own); a reference to an object against
    /// one to a type no supertrait names, E0277 (`&A: PartialEq<&B>` needs `A: PartialEq<B>`). None where l is no
    /// object
    #[cold]
    #[inline(never)]
    fn dyn_cmp(&mut self, e: &Expr, op: &str, lt: Ty, left: &Expr, right: &Expr, expected: Option<Ty>) -> R<Option<V>> {
        let tr = if matches!(op, "==" | "!=") { "PartialEq" } else { "PartialOrd" };
        if self.prog.tdb.user.contains(tr) {
            return Ok(None);
        }
        let d = match lt {
            Ty::Dyn(d) => d,
            Ty::Ref(_, Ty::Dyn(d)) => *d,
            _ => return Ok(None),
        };
        let base = super::p1_expr::dyn_base(crate::types::dyn_autos(d.as_str()).0);
        // (Program::peq / pord hold the impls written with a right-hand side; `impl PartialEq for dyn Foo`'s method is
        // `__dyn_Foo::eq`, by its name and receiver)
        let (cands, bare) = if tr == "PartialEq" { (&self.prog.peq, "::eq") } else { (&self.prog.pord, "::partial_cmp") };
        let of_dyn = |id: u32| matches!(self.prog.sigs[id as usize].params.first(),
            Some(Ty::Ref(_, Ty::Dyn(x))) if super::p1_expr::dyn_base(crate::types::dyn_autos(x.as_str()).0) == base);
        let for_dyn = cands.iter().any(|&id| of_dyn(id))
            || (0..self.prog.names.len() as u32).any(|id| self.prog.names[id as usize].ends_with(bare) && of_dyn(id));
        // (`partial_cmp` of such an impl is not found as a method of the object: not told here)
        if for_dyn && tr == "PartialOrd" {
            return Ok(None);
        }
        let (obj, recv, arg, rhs) = match (lt, self.peek(right)) {
            (Ty::Dyn(d), Some(rt)) => (d, paren(left), Expr::Ref(false, Box::new(paren(right))), (rt, false)),
            (Ty::Ref(_, Ty::Dyn(d)), Some(Ty::Ref(_, rt))) if for_dyn || !matches!(rt, Ty::Dyn(_)) => {
                (*d, Expr::Paren(Box::new(Expr::Unary("*".into(), Box::new(paren(left)), Default::default()))), paren(right), (*rt, true))
            }
            _ => return Ok(None),
        };
        if !for_dyn {
            let given = self.dyn_cmp_rhs(obj.as_str(), tr);
            if given.is_empty() {
                // (a supertrait std's comparison trait is for whose declaration the program does not hold, `trait Foo:
                // PartialEq<i32>` with no impl of PartialEq of the program's: not told here)
                if !self.user_code || super::p1_expr::names_super(self.prog, base, tr) {
                    return Ok(None);
                }
                let msg = format!("binary operation `{op}` cannot be applied to type `{}` (E0369)", self.prog.tn(lt));
                return Err(self.at(self.op_pos(e), msg));
            }
            if let (rt, true) = rhs
                && self.user_code
                && !given.contains(&rt)
            {
                let msg = format!("can't compare `{}` with `{}` (E0277)", self.prog.tn(Ty::Dyn(obj)), self.prog.tn(rt));
                return Err(self.at(self.op_pos(e), msg));
            }
        }
        // (the call is std's trait's, as the operator's: not a method of the same name of the object's own trait,
        // `trait A: PartialEq<Foo> { fn eq(&self, _: &Foo) -> bool }`)
        if tr == "PartialEq" {
            let call = mcall(recv, "eq", vec![arg]);
            let ne = if op == "!=" { Expr::Unary("!".into(), Box::new(Expr::Paren(Box::new(call))), Default::default()) } else { call };
            let ne = self.keep_expr(ne);
            let call = match ne {
                Expr::Unary(_, inner, _) => match &**inner {
                    Expr::Paren(call) => &**call,
                    call => call,
                },
                call => call,
            };
            self.explicit_traits.insert(call as *const Expr as usize, tr.to_string());
            return self.expr(ne, expected).map(Some);
        }
        let call = self.keep_expr(mcall(recv, "partial_cmp", vec![arg]));
        self.explicit_traits.insert(call as *const Expr as usize, tr.to_string());
        let (v, t) = self.expr(call, None)?;
        let Some(v) = v else { return Ok(Some((None, Ty::Never))) };
        let (c, _) = self.call_named("__exr_pord_code", vec![Ty::Unit], &[(v, Ty::Ref(false, intern(t)))], SP)?;
        let e = self.ord_code_test(c.unwrap(), op);
        Ok(Some((Some(e), Ty::Bool)))
    }

    /// `l == r` (types differ) by an impl of PartialEq<R>. Self type S and right side R match either the value's type
    /// or its pointee (`&[T]` with `impl .. for [T]`, `&[T; N]` with `PartialEq<[T; N]>`)
    pub(crate) fn trait_eq(&mut self, l: Value, lt: Ty, r: Value, rt: Ty, span: Sp) -> R<Option<Value>> {
        let cands = self.prog.peq.clone();
        Ok(self.trait_bin(&cands, l, lt, r, rt, span)?.and_then(|v| v.0))
    }

    /// Picks from cands (candidates `fn m(&self, other: &R)`) the one that fits the types of l and r, and calls it
    pub(crate) fn trait_bin(&mut self, cands: &[u32], l: Value, lt: Ty, r: Value, rt: Ty, span: Sp) -> R<Option<V>> {
        // (value type t, whether to add a reference): for a value, pass &t; for a reference, its pointee is the type
        let views = |t: Ty| -> Vec<(Ty, bool)> {
            match t {
                Ty::Ref(_, i) => vec![(t, true), (*i, false)],
                Ty::Str | Ty::Slice(_) => vec![(t, false)],
                t => vec![(t, true)],
            }
        };
        // Prefer an exact operand type over a dereferenced view. At the same
        // view, try the concrete impl before a structurally matching generic one.
        let concrete = |id: &&u32| !self.prog.sigs[**id as usize].is_generic();
        let right = views(rt);
        let mut rejected = None;
        for (xl, addl) in views(lt) {
            for &(xr, addr) in &right {
                for &id in cands.iter().filter(concrete).chain(cands.iter().filter(|id| !concrete(id))) {
                    let sig = &self.prog.sigs[id as usize];
                    let (Some(&Ty::Ref(_, ps)), Some(&Ty::Ref(_, pr))) = (sig.params.first(), sig.params.get(1)) else {
                        continue;
                    };
                    // (a reference side of the impl's as written, shared or mut: `v == s` of an `s: &mut [u8]` is
                    // std's `impl PartialEq<&mut [U]> for Vec<T>`'s, or its `[U]` one through the reference, not the
                    // `&[U]` one, whose `eq` takes a `&&[U]`)
                    let mutability_differs = |p: Ty, x: Ty| matches!((p, x), (Ty::Ref(pm, _), Ty::Ref(xm, _)) if pm != xm);
                    if mutability_differs(*ps, xl) || mutability_differs(*pr, xr) {
                        continue;
                    }
                    let mut sol = vec![None; sig.generics.len()];
                    if !(self.prog.match_ty(*ps, xl, &mut sol) && self.prog.match_ty(*pr, xr, &mut sol)) {
                        continue;
                    }
                    let Some(targs) = sol.into_iter().collect::<Option<Vec<Ty>>>() else { continue; };
                    // Bounds can refer to type arguments solved from either operand.
                    let instance = match self.request_call_instance(id, targs) {
                        Ok(instance) => instance,
                        Err(error) => {
                            rejected.get_or_insert(error);
                            continue;
                        }
                    };
                    let la = if addl { self.addr_of_value(l, lt) } else { l };
                    let ra = if addr { self.addr_of_value(r, rt) } else { r };
                    let v = self.call_instance(instance, &[(la, Ty::Ref(false, intern(xl))), (ra, Ty::Ref(false, intern(xr)))], span)?;
                    return Ok(Some(v));
                }
            }
        }
        match rejected {
            Some(error) => err(span, error),
            None => Ok(None),
        }
    }

    /// Decides `<` and so on from partial_cmp's result code (-1 / 0 / 1, None is 2)
    pub(crate) fn ord_code_test(&mut self, c: Value, op: &str) -> Value {
        let is = |this: &mut Self, k: i64| this.b.ins().icmp_imm_s(IntCC::Equal, c, k);
        match op {
            "<" => is(self, -1),
            ">" => is(self, 1),
            // (<= is -1 or 0, >= is 0 or 1. None (2) is false for all)
            "<=" => {
                let (x, y) = (is(self, -1), is(self, 0));
                self.b.ins().bor(x, y)
            }
            _ => {
                let (x, y) = (is(self, 1), is(self, 0));
                self.b.ins().bor(x, y)
            }
        }
    }

    /// An explicit PartialOrd bound matching `want`, or a unique RHS type for inference.
    #[cold]
    pub(crate) fn placeholder_order_rhs(&self, bounds: &[String], want: Option<Ty>) -> Option<Ty> {
        let mut found = None;
        for bound in bounds {
            if let Some((name, args)) = crate::ast_summary::bound_args(bound)
                && name == "PartialOrd"
                && let [rhs] = args.as_slice()
                && let Ok(rhs) = self.prog.resolve_env(rhs, &self.env)
            {
                match want {
                    Some(ty) if ty == rhs => return Some(rhs),
                    Some(_) => continue,
                    None if found.is_some_and(|ty| ty != rhs) => return None,
                    None => found = Some(rhs),
                }
            }
        }
        found
    }

    /// The R of lt's comparison impls that fits the right side's shape (literal, tuple, array), if exactly one does
    /// One of lt / rt is (a reference to) a placeholder and a bound gives `lt: tr<..>`: the placeholder's own bounds
    /// (`T: PartialEq<U>`), or a where clause of the fn being compiled whose type is lt's (`Ident: PartialEq<I>`)
    pub(crate) fn ph_cmp_bound(&self, lt: Ty, rt: Ty, tr: &str) -> bool {
        let bare = |mut t: Ty| {
            while let Ty::Ref(_, i) = t {
                t = *i;
            }
            t
        };
        let (a, b) = (bare(lt), bare(rt));
        let ph = |t: Ty| matches!(t, Ty::Struct(s) if self.prog.is_placeholder(s));
        if !ph(a) && !ph(b) {
            return false;
        }
        let gives = |bs: &[String]| bs.iter().any(|x| x.contains('<') && x.split('<').next().unwrap_or(x).trim() == tr);
        // (in the forwarding impl itself, `impl<'a, T: ?Sized> PartialOrd<&'a T> for Bytes where Bytes: PartialOrd<T>`
        // (bytes'), whose where clause on Self is not among the fn's preds and of whose trait the trait solver keeps no
        // clauses: the right side one of its parameters, Self the left)
        let rs = &self.prog.sigs[self.root as usize];
        if ph(b) && rs.self_ty == Some(a) && rs.impl_trait.as_deref().is_some_and(|t| t.strip_prefix(tr).is_some_and(|r| r.starts_with('<'))) {
            return true;
        }
        if let Ty::Struct(s) = a {
            if self.prog.structs[s as usize].placeholder.as_deref().is_some_and(gives) {
                return true;
            }
        }
        let Some(preds) = self.prog.fn_preds.get(&self.root) else { return false };
        let names: Vec<&str> = self.prog.sigs[self.root as usize].generics.iter().map(|g| g.0.as_str()).collect();
        // (a where clause's type of the fn's parameters, as the placeholder instance has it: tonic's `impl<'a, VE:
        // ValueEncoding, T: ?Sized> PartialEq<&'a T> for MetadataValue<VE> where MetadataValue<VE>: PartialEq<T>`)
        let is_a = |t: Ty| t == a || self.prog.has_param(t) && self.prog.match_ty(t, a, &mut vec![None; names.len()]);
        preds.iter().any(|(syn, q, bs)| q.is_empty() && gives(bs) && self.prog.resolve_g(syn, &names).is_ok_and(is_a))
    }

    pub(crate) fn rhs_hint_from_impls(&self, cands: &[u32], lt: Ty, rhs: &Expr) -> Option<Ty> {
        if cands.is_empty() {
            return None;
        }
        let fits = |t: Ty, e: &Expr| -> bool {
            match strip_paren(e) {
                Expr::Lit(l, _) if matches!(lit::lit(l), Some(Lit::Int(_))) => t.is_int(),
                Expr::Lit(l, _) if matches!(lit::lit(l), Some(Lit::Float(_))) => t.is_float(),
                Expr::Unary(op, _, _) if op == "-" => t.is_int() || t.is_float(),
                Expr::Tuple(tp) => matches!(t, Ty::Struct(sid) if self.prog.is_tuple(self.prog.base_of(sid))
                    && self.prog.structs[sid as usize].args.len() == tp.len()),
                Expr::Array(a) => matches!(t, Ty::Array(_, n) if n as usize == a.len()),
                e @ (Expr::Call(..) | Expr::MethodCall(..)) => self.lets.get(&(e as *const Expr as usize)) == Some(&t),
                _ => false,
            }
        };
        let lt0 = match lt {
            Ty::Ref(_, i) => *i,
            t => t,
        };
        // A constructor can already have a different type argument from the left operand.
        // Keep that type when a heterogeneous comparison impl accepts both operands.
        // (`v == vec!["a"]` of a `v: Vec<String>`: the macro's own `Vec<&str>`, by `impl PartialEq<Vec<U>> for Vec<T>`)
        let vec_macro = |e: &Expr| matches!(e, Expr::Macro(p, ..) if p.segs.len() == 1 && p.segs[0].name == "vec");
        if let rhs @ (Expr::Call(..) | Expr::MethodCall(..) | Expr::Macro(..)) = strip_paren(rhs)
            && (!matches!(rhs, Expr::Macro(..)) || vec_macro(rhs))
            // (a macro's copy of the operand, `assert!(v == vec!["a"])`: its type by the copy's text)
            && let Some(rt) = self.lets.get(&(rhs as *const Expr as usize)).copied().or_else(|| vec_macro(rhs).then(|| self.peek(rhs)).flatten())
            && rt != lt0
            && cands.iter().any(|&id| {
                let sig = &self.prog.sigs[id as usize];
                let (Some(&Ty::Ref(_, ps)), Some(&Ty::Ref(_, pr))) = (sig.params.first(), sig.params.get(1)) else { return false };
                [lt, lt0].into_iter().any(|lhs| {
                    let mut sol = vec![None; sig.generics.len()];
                    self.prog.match_ty(*ps, lhs, &mut sol) && self.prog.match_ty(*pr, rt, &mut sol)
                })
            })
        {
            return Some(rt);
        }
        let infer_generic = !lt0.is_int() && super::p2_call::is_unsuffixed_int_lit(rhs);
        let mut found = None;
        for &id in cands {
            let sig = &self.prog.sigs[id as usize];
            let (Some(&Ty::Ref(_, ps)), Some(&Ty::Ref(_, pr))) = (sig.params.first(), sig.params.get(1)) else { continue };
            let hint = if sig.is_generic() {
                if !infer_generic || !pr.is_int() && !self.prog.has_param(*pr) {
                    continue;
                }
                // A bound on the impl's receiver can rule out an otherwise matching integer RHS.
                std::iter::once(lt).chain((lt0 != lt).then_some(lt0)).find_map(|lhs| {
                    let mut solution = vec![None; sig.generics.len()];
                    if !self.prog.match_ty_exact(*ps, lhs, &mut solution) || !self.prog.impl_sized_args_fit(id, &solution) {
                        return None;
                    }
                    let args = solution.into_iter().collect::<Option<Vec<_>>>()?;
                    let hint = self.prog.subst(*pr, &args);
                    (hint.is_int() && self.prog.impl_bounds_hold(id, lhs)
                        && self.prog.fn_pred_error(id, &args).is_none()).then_some(hint)
                })
            } else {
                (!self.prog.has_param(*pr) && (*ps == lt || *ps == lt0) && fits(*pr, rhs)).then_some(*pr)
            };
            if let Some(hint) = hint {
                if found.is_some_and(|prior| prior != hint) {
                    return None;
                }
                found = Some(hint);
            }
        }
        found
    }

    /// A reference to the value v of type t (an address for an aggregate)
    pub(crate) fn addr_of_value(&mut self, v: Value, t: Ty) -> Value {
        if t.is_agg() {
            return v;
        }
        let a = self.temp(t);
        self.b.ins().store(mf(), v, a, 0);
        a
    }

    /// Whether a and b (values of type t; addresses for an aggregate) are equal (an i8 0/1)
    pub(crate) fn agg_eq(&mut self, a: Value, b: Value, t: Ty, span: Sp) -> R<Value> {
        if let Ty::Struct(sid) = t {
            // (PartialEq's `eq(&self, other) -> bool`, where the name's first fn is another `eq`: crypto-bigint's
            // associated `SignedInt::eq(a: &Self, b: &Self) -> Choice` beside its PartialEq impl)
            // (and with no fn of the name, a program's `impl<Rhs> PartialEq<Rhs> for S`, which compares S with itself too)
            let found = match self.prog.std_method(sid, "eq") {
                Some(id) if self.prog.sigs[id as usize].has_self && self.prog.sigs[id as usize].ret == Ty::Bool => Some(id),
                named => self.partial_eq_beside(sid, t, named.is_some()),
            };
            if let Some(id) = found {
                let sig0 = self.prog.sigs[id as usize].clone();
                let (fid, sig) = if sig0.is_generic() {
                    // eq of a generic impl (`impl<T: PartialEq> Vec<T>`): instantiate it
                    let mut sol = vec![None; sig0.generics.len()];
                    if let Some(st) = sig0.self_ty {
                        self.prog.match_ty(st, t, &mut sol);
                    }
                    let r = Ty::Ref(false, intern(t));
                    self.resolve_call(id, &[r, r], sol, None, span)?
                } else {
                    (id, sig0)
                };
                let f = self.fref(fid, &sig);
                let call = self.call_abi(f, &sig, &[a, b]);
                return Ok(self.b.inst_results(call)[0]);
            }
        }
        self.eq_at(a, b, t, span)
    }

    /// PartialEq's `fn eq(&self, other: &T) -> bool` for sid's type t itself, where the type's first fn named `eq` is
    /// another (named) or it has none: of the fns of the name, its PartialEq impl's, else of a program's `impl<Rhs>
    /// PartialEq<Rhs> for S` (peq). None for a derived PartialEq, which eq_at compares field by field, and where only
    /// another trait's `eq(&self, &Self) -> bool` is there, which `==` does not call
    #[inline(never)]
    fn partial_eq_beside(&self, sid: u32, t: Ty, named: bool) -> Option<u32> {
        let base = self.prog.base_of(sid);
        if self.prog.is_tuple(sid) || self.prog.derived.get(&base).is_some_and(|ds| ds.iter().any(|d| d == "PartialEq")) {
            return None;
        }
        if named {
            let key = format!("{}::eq", self.prog.structs[base as usize].name);
            let rhs = Ty::Ref(false, intern(t));
            let of_partial_eq = |c: &u32| {
                let sig = &self.prog.sigs[*c as usize];
                let mut sol = vec![None; sig.generics.len()];
                sig.has_self && sig.ret == Ty::Bool && sig.params.len() == 2 && self.prog.match_ty(sig.params[1], rhs, &mut sol)
                    && sig.impl_trait.as_deref().is_some_and(|tr| tr.split('<').next().unwrap_or(tr).trim().rsplit("::").next() == Some("PartialEq"))
            };
            if let Some(id) = self.prog.overloads.get(&key).and_then(|g| g.iter().copied().find(of_partial_eq)) {
                return Some(id);
            }
        }
        if self.prog.peq.is_empty() {
            return None;
        }
        self.prog.cmp_impls_with_itself(sid, t, "PartialEq").first().map(|&(id, _)| id)
    }

    pub(crate) fn eq_at(&mut self, a: Value, b: Value, t: Ty, span: Sp) -> R<Value> {
        struct Pop;
        impl Drop for Pop {
            fn drop(&mut self) {
                EQ_PATH.with(|path| path.borrow_mut().pop());
            }
        }
        let (again, depth, top) = EQ_PATH.with(|path| {
            let path = path.borrow();
            (path.contains(&t), path.len(), path.first().copied().unwrap_or(t))
        });
        // Re-entering an aggregate through a slice would expand the same
        // fields indefinitely. Both operands are addresses, so the existing
        // monomorphized equality helper can call itself for the nested pair.
        if again && t.is_agg() && self.prog.index.contains_key("__exr_eq") {
            let r = Ty::Ref(false, intern(t));
            let (v, _) = self.call_named("__exr_eq", vec![t], &[(a, r), (b, r)], span)?;
            return Ok(v.unwrap());
        }
        if again || depth >= EQ_DEPTH_LIMIT {
            let top = self.prog.tn(top);
            return err(span, if again {
                format!("`==` on `{top}` is not supported yet: the type holds itself (through a slice or a reference), and its comparison is written out field by field without end")
            } else {
                format!("`==` on `{top}` is not supported yet: its comparison is written out field by field more than {EQ_DEPTH_LIMIT} levels deep")
            });
        }
        EQ_PATH.with(|path| path.borrow_mut().push(t));
        let _pop = Pop;
        self.eq_at_inner(a, b, t, span)
    }

    fn eq_at_inner(&mut self, a: Value, b: Value, t: Ty, span: Sp) -> R<Value> {
        let one = |this: &mut Self| this.b.ins().iconst(types::I8, 1);
        match t {
            // (a `!` in a variant no value has, `None::<!>`)
            Ty::Unit | Ty::Never => Ok(one(self)),
            // (what `where Self: PartialEq` compares in the fn's own body, whatever the fields' types are)
            Ty::Struct(_) if self.user_code && self.prog.given_by_clause(t, "PartialEq") => Ok(one(self)),
            // (a fat raw pointer: its data word and its metadata word)
            t if t.is_fat() && matches!(t, Ty::Ptr(..)) => {
                let (pa, pb) = (self.load_pointer_word(a, 0), self.load_pointer_word(b, 0));
                let (ma, mb) = (self.load_fat_metadata(a, 0), self.load_fat_metadata(b, 0));
                let d = self.b.ins().icmp(IntCC::Equal, pa, pb);
                let m = self.b.ins().icmp(IntCC::Equal, ma, mb);
                Ok(self.b.ins().band(d, m))
            }
            Ty::Fn(_) if self.user_code && (self.const_fn || self.const_initializer) => err(span, "pointers cannot be reliably compared during const eval"),
            t if t.is_int() || matches!(t, Ty::Bool | Ty::Char | Ty::Ptr(..) | Ty::Fn(_)) => Ok(self.b.ins().icmp(IntCC::Equal, a, b)),
            t if t.is_float() => Ok(self.b.ins().fcmp(FloatCC::Equal, a, b)),
            // `&str` / `&[T]`: compare by length and contents
            // (`Box<[T]>` / `Box<str>` likewise: the same (pointer, length) pair)
            Ty::Ref(_, Ty::Str | Ty::Slice(_)) | Ty::Box(Ty::Str | Ty::Slice(_)) => {
                let e = match t {
                    Ty::Ref(_, Ty::Slice(e)) | Ty::Box(Ty::Slice(e)) => **e,
                    _ => Ty::U8,
                };
                let (es, _) = self.prog.size_align(e);
                let pa = self.load_pointer_word(a, 0);
                let la = self.load_fat_metadata(a, 0);
                let pb = self.load_pointer_word(b, 0);
                let lb = self.load_fat_metadata(b, 0);
                let done = self.b.create_block();
                let res = self.b.append_block_param(done, types::I8);
                let head = self.b.create_block();
                let body = self.b.create_block();
                let i = self.b.declare_var(types::I64);
                let z = self.b.ins().iconst(types::I64, 0);
                self.b.def_var(i, z);
                let zero8 = self.b.ins().iconst(types::I8, 0);
                let same_len = self.b.ins().icmp(IntCC::Equal, la, lb);
                self.b.ins().brif(same_len, head, &[], done, &[zero8]);
                self.b.switch_to_block(head);
                let iv = self.b.use_var(i);
                let more = self.b.ins().icmp(IntCC::UnsignedLessThan, iv, la);
                let one8 = self.b.ins().iconst(types::I8, 1);
                self.b.ins().brif(more, body, &[], done, &[one8]);
                self.b.switch_to_block(body);
                let off = self.b.ins().imul_imm_s(iv, es as i64);
                let xa = self.b.ins().iadd(pa, off);
                let xb = self.b.ins().iadd(pb, off);
                let (x, y) = match clif_ty(e) {
                    Some(ct) if !e.is_agg() => (self.load_scalar(e, ct, xa, 0), self.load_scalar(e, ct, xb, 0)),
                    _ => (xa, xb),
                };
                let eq = self.agg_or_scalar_eq(x, y, e, span)?;
                let next = self.b.ins().iadd_imm_s(iv, 1);
                self.b.def_var(i, next);
                let zero8 = self.b.ins().iconst(types::I8, 0);
                self.b.ins().brif(eq, head, &[], done, &[zero8]);
                self.b.switch_to_block(done);
                Ok(res)
            }
            // (a struct behind a Box / reference goes to the glue fn: a recursive `enum T { R(&'static T) }` is not inlined)
            Ty::Box(inner @ Ty::Struct(_)) | Ty::Ref(_, inner @ Ty::Struct(_)) if self.prog.index.contains_key("__exr_eq") => {
                let r = Ty::Ref(false, intern(*inner));
                let (v, _) = self.call_named("__exr_eq", vec![*inner], &[(a, r), (b, r)], span)?;
                Ok(v.unwrap())
            }
            // References and Boxes compare by the pointee's value
            Ty::Ref(_, inner) | Ty::Box(inner) if !t.is_fat() => {
                let (x, y) = match clif_ty(*inner) {
                    Some(ct) if !inner.is_agg() => (self.load_scalar(*inner, ct, a, 0), self.load_scalar(*inner, ct, b, 0)),
                    _ => (a, b),
                };
                self.agg_or_scalar_eq(x, y, *inner, span)
            }
            // (an object by the program's impl for it, `impl PartialEq for dyn Shape`, as std's `impl<T: ?Sized +
            // PartialEq> PartialEq for Box<T>` and `&A`'s compare what they point to; a Box first by the program's impl
            // for the Box itself, `impl PartialEq for Box<dyn Shape>`. a and b are the addresses of the (data, vtable)
            // pairs, as a `&dyn Shape`'s value is)
            Ty::Ref(_, object @ Ty::Dyn(d)) | Ty::Box(object @ Ty::Dyn(d)) => {
                // (the impl's `eq`, by the name of its self type, `__dyn_Shape::eq` / `Box::eq`, or one of PartialEq's
                // with an argument (peq): of `fn eq(&self, other: &X)` for x itself)
                let of = |this: &Self, owner: &str, x: Ty| -> Vec<u32> {
                    let keys = [format!("{owner}::eq"), format!("{owner}::<PartialEq>::eq")];
                    let named = keys.iter().flat_map(|k| this.prog.overloads.get(k).into_iter().flatten().chain(this.prog.index.get(k)).copied());
                    let mut ids: Vec<u32> = named.chain(this.prog.peq.iter().copied()).filter(|&id| {
                        let sig = &this.prog.sigs[id as usize];
                        !sig.is_generic() && sig.ret == Ty::Bool
                            && sig.impl_trait.as_deref().is_some_and(|tr| tr.split('<').next().unwrap_or(tr).trim().rsplit("::").next() == Some("PartialEq"))
                            && matches!(sig.params.as_slice(), [Ty::Ref(_, s), Ty::Ref(_, o)] if **s == x && **o == x)
                    }).collect();
                    ids.sort_unstable();
                    ids.dedup();
                    ids
                };
                let principal = crate::types::dyn_autos(d).0.split('<').next().unwrap_or(d).trim();
                let principal = principal.rsplit("::").next().unwrap_or(principal);
                let boxed = if matches!(t, Ty::Box(_)) { of(self, "Box", t) } else { vec![] };
                let (cands, view) = if boxed.is_empty() {
                    (of(self, &format!("__dyn_{principal}"), *object), Ty::Ref(false, intern(*object)))
                } else {
                    (boxed, t)
                };
                if let Some((Some(v), _)) = self.trait_bin(&cands, a, view, b, view, span)? {
                    return Ok(v);
                }
                err(span, format!("`==` is not supported for `{}`", self.prog.tn(t)))
            }
            Ty::Array(e, n) => {
                let (es, _) = self.prog.size_align(*e);
                let mut acc = one(self);
                for i in 0..n {
                    let (x, y) = self.load_field(a, b, *e, i * es);
                    let c = self.agg_or_scalar_eq(x, y, *e, span)?;
                    acc = self.b.ins().band(acc, c);
                }
                Ok(acc)
            }
            // (the prelude's Rc / Arc by their values, as std's `impl<T: ?Sized + PartialEq> PartialEq for Rc<T>`: the
            // pointer field is laid out as a `&T`, thin or a pair)
            Ty::Struct(sid) if self.prog.is_prelude_rc(self.prog.base_of(sid)) => {
                let inner = self.prog.structs[sid as usize].args.first().copied().unwrap_or(Ty::Unit);
                let r = Ty::Ref(false, intern(inner));
                if r.is_fat() {
                    self.eq_at(a, b, r, span)
                } else {
                    let (pa, pb) = (self.load_pointer_word(a, 0), self.load_pointer_word(b, 0));
                    self.eq_at(pa, pb, r, span)
                }
            }
            Ty::Struct(sid) => {
                if t.is_dst_struct() && let Some(field) = self.unsized_newtype_field(sid) {
                    return self.eq_at(a, b, Ty::Ref(false, intern(field)), span);
                }
                let sd = &self.prog.structs[sid as usize];
                if !sd.is_enum {
                    let fields = sd.fields.clone();
                    // (scalar fields: all compared; otherwise the comparison stops at the first unequal field, as
                    // derive(PartialEq) does: a later field's `eq` may not be called)
                    if fields.iter().all(|f| f.1.is_int() || matches!(f.1, Ty::Bool | Ty::Char | Ty::Unit)) {
                        let mut acc = one(self);
                        for (_, ft, off) in fields {
                            let (x, y) = self.load_field(a, b, ft, off);
                            let c = self.agg_or_scalar_eq(x, y, ft, span)?;
                            acc = self.b.ins().band(acc, c);
                        }
                        return Ok(acc);
                    }
                    let done = self.b.create_block();
                    let res = self.b.append_block_param(done, types::I8);
                    // (a `#[repr(packed)]` struct's fields may be misaligned: an aggregate one is compared from aligned
                    // copies, as rustc's derive copies them out)
                    let packed = self.prog.packed.contains_key(&self.prog.structs[self.prog.base_of(sid) as usize].name);
                    for (_, ft, off) in fields {
                        let (mut x, mut y) = self.load_field(a, b, ft, off);
                        if packed && ft.is_agg() {
                            let (tx, ty) = (self.temp(ft), self.temp(ft));
                            self.copy(tx, x, ft);
                            self.copy(ty, y, ft);
                            x = tx;
                            y = ty;
                        }
                        let c = self.agg_or_scalar_eq(x, y, ft, span)?;
                        let next = self.b.create_block();
                        let z = self.b.ins().iconst(types::I8, 0);
                        self.b.ins().brif(c, next, &[], done, &[z]);
                        self.b.switch_to_block(next);
                    }
                    let o = one(self);
                    self.b.ins().jump(done, &[o]);
                    self.b.switch_to_block(done);
                    return Ok(res);
                }
                // enum: the tags are equal, and so are that variant's fields
                let variants = sd.variants.iter().map(|v| (v.discr, v.fields.clone())).collect::<Vec<_>>();
                let ta = self.load_tag(a, 0, sid);
                let tb = self.load_tag(b, 0, sid);
                let tag_eq = self.b.ins().icmp(IntCC::Equal, ta, tb);
                // If the fields are all numbers, compare all variants without branching (safe to read)
                let plain = variants
                    .iter()
                    .all(|(_, fs)| fs.iter().all(|f| f.1.is_int() || f.1.is_float() || matches!(f.1, Ty::Bool | Ty::Char | Ty::Unit)));
                if plain {
                    let mut any = self.b.ins().iconst(types::I8, 0);
                    for (discr, fields) in variants {
                        let is_v = self.tag_eq(ta, discr);
                        let mut acc = is_v;
                        for (_, ft, off) in fields {
                            let (x, y) = self.load_field(a, b, ft, off);
                            let c = self.agg_or_scalar_eq(x, y, ft, span)?;
                            acc = self.b.ins().band(acc, c);
                        }
                        any = self.b.ins().bor(any, acc);
                    }
                    return Ok(self.b.ins().band(tag_eq, any));
                }
                // Branch on the tag, then compare only that variant's fields
                // (reading another variant's place would follow a String's pointer when it is `None`, and so on)
                let done = self.b.create_block();
                let res = self.b.append_block_param(done, types::I8);
                let zero = self.b.ins().iconst(types::I8, 0);
                let start = self.b.create_block();
                self.b.ins().brif(tag_eq, start, &[], done, &[zero]);
                self.b.switch_to_block(start);
                for (discr, fields) in variants {
                    if fields.is_empty() {
                        let is_v = self.tag_eq(ta, discr);
                        let one_v = self.b.ins().iconst(types::I8, 1);
                        let next = self.b.create_block();
                        self.b.ins().brif(is_v, done, &[one_v], next, &[]);
                        self.b.switch_to_block(next);
                        continue;
                    }
                    let is_v = self.tag_eq(ta, discr);
                    let vb = self.b.create_block();
                    let next = self.b.create_block();
                    self.b.ins().brif(is_v, vb, &[], next, &[]);
                    self.b.switch_to_block(vb);
                    // A later field may have a user-defined PartialEq.
                    // Only evaluate it when every earlier field was equal.
                    let mut fields = fields.into_iter().peekable();
                    while let Some((_, ft, off)) = fields.next() {
                        let (x, y) = self.load_field(a, b, ft, off);
                        let c = self.agg_or_scalar_eq(x, y, ft, span)?;
                        if fields.peek().is_none() {
                            self.b.ins().jump(done, &[c]);
                            break;
                        }
                        let rest = self.b.create_block();
                        self.b.ins().brif(c, rest, &[], done, &[zero]);
                        self.b.switch_to_block(rest);
                    }
                    self.b.switch_to_block(next);
                }
                let z2 = self.b.ins().iconst(types::I8, 0);
                self.b.ins().jump(done, &[z2]);
                self.b.switch_to_block(done);
                Ok(res)
            }
            t => err(span, format!("`==` is not supported for `{}`", self.prog.tn(t))),
        }
    }

    pub(crate) fn agg_or_scalar_eq(&mut self, x: Value, y: Value, t: Ty, span: Sp) -> R<Value> {
        if t.is_agg() { self.agg_eq(x, y, t, span) } else { self.eq_at(x, y, t, span) }
    }

    /// The values of type t at a + off / b + off (addresses for an aggregate)
    pub(crate) fn load_field(&mut self, a: Value, b: Value, t: Ty, off: u32) -> (Value, Value) {
        match clif_ty(t) {
            Some(ct) if !t.is_agg() => (self.load_scalar(t, ct, a, off as i32), self.load_scalar(t, ct, b, off as i32)),
            _ => (self.addr_plus(a, off as i32), self.addr_plus(b, off as i32)),
        }
    }

    /// b is the whole operation (Binary / AssignOp, taken only for its span), op the operator without `=`
    pub(crate) fn arith(&mut self, b_expr: &Expr, op: &str, l: Value, lt: Ty, r: Value, rt: Ty) -> R<Value> {
        if matches!(op, "<<" | ">>") {
            if !lt.is_int() || !rt.is_int() {
                return err(SP, "shift of non-integer");
            }
            let target_type = self.prog.target_integer_type(lt);
            let width = i64::from(target_type.bits());
            let amount = self.iconst_of(r);
            let valid = amount.is_some_and(|k| (0..width).contains(&k));
            if target_type != lt && self.user_code && !self.prog.allow_arithmetic_overflow
                && let Some(k) = amount && !valid
            {
                let direction = if op == "<<" { "left" } else { "right" };
                return err(SP, format!("attempt to shift {direction} by `{k}`, which would overflow"));
            }
            if self.overflow_checks && !valid {
                // A shift by the type's width or more (a negative amount is large as unsigned too)
                let bad = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThanOrEqual, r, width);
                self.ovf_panic(bad, if op == "<<" { 7 } else { 8 }, expr_start(b_expr));
            }
            let r = if target_type != lt && !valid { self.b.ins().band_imm_u(r, width - 1) } else { r };
            let ins = self.b.ins();
            let result = match op {
                "<<" => ins.ishl(l, r),
                _ if lt.signed() => ins.sshr(l, r),
                _ => ins.ushr(l, r),
            };
            if target_type != lt && op == "<<" {
                let operand = self.normalize_target_integer(lt, l);
                let normal = self.b.ins().icmp(IntCC::Equal, l, operand);
                let narrowed = self.normalize_target_integer(lt, result);
                return Ok(self.b.ins().select(normal, narrowed, result));
            }
            return Ok(result);
        }
        // The prelude's char range (`'a'..='e'`) gets the next char with `v + 1`
        if lt == Ty::Char && rt.is_int() && matches!(op, "+" | "-") {
            let r32 = match rt.bits() {
                32 => r,
                b if b > 32 => self.b.ins().ireduce(types::I32, r),
                _ => self.b.ins().uextend(types::I32, r),
            };
            return Ok(if op == "+" { self.b.ins().iadd(l, r32) } else { self.b.ins().isub(l, r32) });
        }
        // (`true * x`: bool has no arithmetic, E0369 at the operator whatever the right side is; with operators the
        // program implements for bool, `impl Mul<M> for bool`, a right side of another type is E0308 at it against the
        // one impl's, or E0277 at the operator among two or more, as rustc has it)
        if let (Ty::Bool, "+" | "-" | "*" | "/" | "%", Expr::Binary(_, _, right, sp)) = (lt, op, b_expr) {
            let impls = || self.prog.primitive_binary_operators.iter().filter(|&&(l, _, o, _)| l == Ty::Bool && o == op);
            match (impls().next(), impls().nth(1)) {
                (None, _) => return Err(self.at(sp.at, self.cannot_op(op, lt, right))),
                _ if impls().any(|&(_, r, _, _)| r == rt) => {}
                (Some(&(_, want, _, _)), None) => self.same(expr_start(right), rt, want)?,
                _ => return Err(self.at(sp.at, self.cannot_op(op, lt, right).replace("(E0369)", "(E0277)"))),
            }
        }
        self.same(SP, rt, lt)?;
        if lt.is_float() {
            return Ok(match op {
                "+" => self.b.ins().fadd(l, r),
                "-" => self.b.ins().fsub(l, r),
                "*" => self.b.ins().fmul(l, r),
                "/" => self.b.ins().fdiv(l, r),
                // (Cranelift has no float remainder, so libm's fmod)
                "%" => {
                    let f = if lt == Ty::F32 { "__exr_fmodf" } else { "__exr_fmod" };
                    let (v, _) = self.call_named(f, vec![], &[(l, lt), (r, lt)], SP)?;
                    v.unwrap()
                }
                _ => return err(SP, format!("unsupported operator for `{}`", self.prog.tn(lt))),
            });
        }
        let bool_ok = matches!(op, "&" | "|" | "^");
        if !(lt.is_int() || (lt == Ty::Bool && bool_ok)) {
            return err(SP, format!("unsupported operator for `{}`", self.prog.tn(lt)));
        }
        let s = lt.signed();
        // Cranelift has no 128-bit division, so it is a prelude function
        if lt.bits() == 128 && matches!(op, "/" | "%") {
            return self.div128(l, r, lt, op == "%", SP);
        }
        // Division by 0 and MIN / -1 panic (even when optimized, as in rustc)
        if lt.is_int() && matches!(op, "/" | "%") && self.user_code {
            let rem = op == "%";
            let cr = self.iconst_of(r);
            if cr.is_none() || cr == Some(0) {
                let zero = self.b.ins().icmp_imm_u(IntCC::Equal, r, 0);
                self.ovf_panic(zero, if rem { 4 } else { 3 }, expr_start(b_expr));
            }
            if s && (cr.is_none() || cr == Some(-1)) {
                let min = self.int_const(lt, crate::program::prim_assoc_const(lt, "MIN").unwrap());
                let am = self.b.ins().icmp(IntCC::Equal, l, min);
                let bm = self.b.ins().icmp_imm_s(IntCC::Equal, r, -1);
                let both = self.b.ins().band(am, bm);
                self.ovf_panic(both, if rem { 10 } else { 9 }, expr_start(b_expr));
            }
        }
        // Overflow of addition, subtraction and multiplication
        if lt.is_int() && self.overflow_checks && matches!(op, "+" | "-" | "*") {
            let kind = match op {
                "+" => 0,
                "-" => 1,
                _ => 2,
            };
            if lt.bits() < 128 || kind == 2 {
                let (v, of) = self.arith_ovf(kind as u8, s, l, r, lt);
                self.ovf_panic(of, kind, expr_start(b_expr));
                return Ok(v);
            }
            // (128 bit: addition and subtraction check the result's sign and order; multiplication is not checked)
            if kind < 2 {
                let v = if kind == 0 { self.b.ins().iadd(l, r) } else { self.b.ins().isub(l, r) };
                let of = if !s {
                    if kind == 0 { self.b.ins().icmp(IntCC::UnsignedLessThan, v, l) } else { self.b.ins().icmp(IntCC::UnsignedLessThan, l, r) }
                } else {
                    let x = if kind == 0 { self.b.ins().bxor(l, v) } else { self.b.ins().bxor(l, r) };
                    let y = if kind == 0 { self.b.ins().bxor(r, v) } else { self.b.ins().bxor(l, v) };
                    let m = self.b.ins().band(x, y);
                    let z = self.int_const(lt, 0);
                    self.b.ins().icmp(IntCC::SignedLessThan, m, z)
                };
                self.ovf_panic(of, kind, expr_start(b_expr));
                return Ok(v);
            }
        }
        let ins = self.b.ins();
        Ok(match op {
            "+" => ins.iadd(l, r),
            "-" => ins.isub(l, r),
            "*" => ins.imul(l, r),
            "/" if s => ins.sdiv(l, r),
            "/" => ins.udiv(l, r),
            "%" if s => ins.srem(l, r),
            "%" => ins.urem(l, r),
            "&" => ins.band(l, r),
            "|" => ins.bor(l, r),
            "^" => ins.bxor(l, r),
            _ => return err(SP, "unsupported binary operator"),
        })
    }

    /// Value of a type-only condition (`__exr_int_kind::<T>() == 0` / `needs_drop::<T>()` / `__exr_is_copy::<T>()` with `!` / `||` / `&&`).
    /// The prelude's per-type branches then skip compiling the unused side (and make no instances for it)
    pub(crate) fn type_cond(&self, e: &Expr) -> Option<bool> {
        let targ = |c: &Expr| -> Option<(String, Ty)> {
            let Expr::Call(func, args) = c else { return None };
            let Expr::Path(qself, p) = &**func else { return None };
            let last = p.segs.last()?;
            // User functions shadow the intrinsic even in conditions folded before codegen.
            if last.name == "needs_drop" && (!args.is_empty() || qself.is_some() || self.fn_item(func).is_some()) {
                return None;
            }
            if last.name == "__exr_is_copy"
                && (!args.is_empty() || qself.is_some() || p.global || p.segs.len() != 1 || self.user_code && self.fn_item(func).is_some())
            {
                return None;
            }
            let Some(GArg::Ty(t)) = last.args.first() else { return None };
            Some((last.name.clone(), self.parse_ty(t).ok()?))
        };
        let int_of = |e: &Expr| -> Option<i64> {
            match strip_paren(e) {
                Expr::Lit(l, _) => match lit::lit(l) {
                    Some(Lit::Int(i)) => i.base10_digits().parse().ok(),
                    _ => None,
                },
                _ => None,
            }
        };
        match strip_paren(e) {
            Expr::Unary(op, x, _) if op == "!" => self.type_cond(x).map(|b| !b),
            Expr::Binary(op, l, r, _) => match op.as_str() {
                "||" => match self.type_cond(l) {
                    Some(true) => Some(true),
                    Some(false) => self.type_cond(r),
                    None => None,
                },
                "&&" => match self.type_cond(l) {
                    Some(false) => Some(false),
                    Some(true) => self.type_cond(r),
                    None => None,
                },
                "==" | "!=" => {
                    // A constant initializer is evaluated for a concrete
                    // instance. Avoid instantiating callbacks or evaluating
                    // associated constants on its untaken branch.
                    if self.const_depth != 0 {
                        for (param, literal) in [(l, r), (r, l)] {
                            if let Some(value) = self.const_generic(strip_paren(param))
                                && self.const_generic_ty(strip_paren(param)).is_none_or(|ty| ty.is_int())
                                && let Some(n) = int_of(literal)
                            {
                                return Some((value == n as u128) == (op == "=="));
                            }
                        }
                    }
                    let c @ Expr::Call(..) = strip_paren(l) else { return None };
                    let (name, t) = targ(c)?;
                    // Select the memory32 decimal converter without instantiating
                    // the prelude's native libc calls (or vice versa).
                    if !self.user_code && name == "size_of" && t == Ty::Usize {
                        return Some((self.prog.pointer_size() as i64 == int_of(r)?) == (op == "=="));
                    }
                    if name != "__exr_int_kind" || self.prog.has_param(t) {
                        return None;
                    }
                    let k = if t.is_int() && t.bits() <= 64 { 1 + t.signed() as i64 } else { 0 };
                    let n = int_of(r)?;
                    Some((k == n) == (op == "=="))
                }
                _ => None,
            },
            c @ Expr::Call(..) => {
                let (name, t) = targ(c)?;
                if self.prog.has_param(t) {
                    return None;
                }
                match name.as_str() {
                    "needs_drop" => Some(self.needs_drop(t)),
                    "__exr_is_copy" => Some(super::borrowck::is_proven_copy(self.prog, t)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Preserve the branch's inferred future type until the enclosing expression coerces it.
    pub(crate) fn future_branch_expected(&self, branch: &Expr, expected: Option<Ty>) -> Option<Ty> {
        if matches!(expected, Some(Ty::Struct(sid)) if self.prog.is_async_fut(sid))
            && let Some(common @ Ty::Struct(sid)) = self.lets.get(&(branch as *const Expr as usize)).copied()
            && !self.prog.is_async_fut(sid)
        {
            Some(common)
        } else {
            expected
        }
    }

    pub(crate) fn if_(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::If(cond, then_branch, else_branch) = e else { unreachable!() };
        let expected = self.future_branch_expected(e, expected);
        // The opaque result's async wrapper is built after the conditional has
        // selected a concrete future. Inference may leave that branch type open.
        let infer_future = self.user_code && expected == Some(self.ret)
            && matches!(self.ret, Ty::Struct(id) if self.prog.is_async_fut(id));
        let expected = if infer_future { None } else { expected };
        if expected.is_none_or(|ty| matches!(ty, Ty::Struct(sid) if self.prog.is_closure(self.prog.base_of(sid))))
            && let Some(Stmt::Expr(then, false)) = then_branch.stmts.last()
            && let Some(otherwise) = else_branch.as_deref()
            && let otherwise = super::borrowck::value_tail(otherwise)
            && [then, otherwise].iter().any(|e| matches!(strip_paren(e), Expr::Closure(..) | Expr::Path(..)))
            && let Some(pointer) = self.closures_lub(&[then, otherwise])
        {
            self.lub_fnptr += 1;
            let result = self.if_(e, Some(pointer));
            self.lub_fnptr -= 1;
            return result;
        }
        // A let chain has a single failure edge outside the binding scope.
        // Lower it as a guard on unit so each failed test drops the successful
        // prefix before entering the else branch, including on shadowing.
        if let Expr::Binary(op, ..) = &**cond {
            if op == "&&" {
                fn chain<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
                    match e {
                        Expr::Binary(op, l, r, _) if op == "&&" => {
                            chain(l, out);
                            chain(r, out);
                        }
                        e => out.push(e),
                    }
                }
                let mut cs = vec![];
                chain(cond, &mut cs);
                if let Some((pat, scrutinee)) = cs.iter().find_map(|c| match c {
                    Expr::Let(pat, scrutinee) => Some((pat, scrutinee)),
                    _ => None,
                }) {
                    if self.user_code && then_branch.spos.edition().unwrap_or(self.edition()) < 2024 {
                        let pos = crate::parse::pat_pos(pat);
                        let pos = if pos.line == 0 { expr_start(scrutinee) } else { pos };
                        return err(pos, "let chains are only allowed in Rust 2024 or later");
                    }
                    let at = cs.iter().map(|c| match c {
                        Expr::Let(_, x) => expr_start(x),
                        c => expr_start(c),
                    }).find(|p| p.line != 0).unwrap_or(SP);
                    let arms = vec![
                        crate::parse::Arm {
                            pat: Pat::Wild, pos: at, guard: Some((**cond).clone()),
                            body: Expr::Block(None, false, then_branch.clone()),
                        },
                        crate::parse::Arm {
                            pat: Pat::Wild, pos: at, guard: None,
                            body: else_branch.as_deref().cloned().unwrap_or(Expr::Tuple(vec![])),
                        },
                    ];
                    let ne = self.keep_expr(Expr::Match(Box::new(Expr::Tuple(vec![])), arms));
                    let Expr::Match(_, arms) = ne else { unreachable!() };
                    let Expr::Block(_, _, body) = &arms[0].body else { unreachable!() };
                    let (mut original, mut copied) = (vec![], vec![]);
                    expr_type_keys(cond, &mut original);
                    expr_type_keys(arms[0].guard.as_ref().unwrap(), &mut copied);
                    block_type_keys(then_branch, &mut original);
                    block_type_keys(body, &mut copied);
                    if let Some(otherwise) = else_branch {
                        expr_type_keys(otherwise, &mut original);
                        expr_type_keys(&arms[1].body, &mut copied);
                    }
                    copy_types(&mut self.lets, original, copied);
                    let h = self.bk_take_hint();
                    self.bk_give_hint(&h);
                    if self.bk.stmt_block == e as *const Expr as usize {
                        self.bk.stmt_block = ne as *const Expr as usize;
                    }
                    return self.expr(ne, expected).map_err(|m| self.at(at, m));
                }
            }
        }
        if let Expr::Let(..) = &**cond {
            return self.if_let(e, cond, expected);
        }
        // (an unannotated `let`'s initializer: so is each branch's value (Bk::exp_hint). Each is checked against what
        // the `let` expects, `let o = if c { Some(v) } else { None };` moves v)
        let hint = self.bk_take_hint();
        // (a condition the types decide: only the side taken)
        match self.type_cond(cond) {
            Some(true) => {
                self.bk.block_hint = hint;
                return self.block(then_branch, expected);
            }
            Some(false) => {
                return match else_branch {
                    Some(e) => {
                        self.bk_give_hint(&hint);
                        self.expr(e, expected)
                    }
                    None => Ok((None, Ty::Unit)),
                };
            }
            None => {}
        }
        // (the condition is a scope of its own: its temporaries are dropped before either branch runs)
        let t0 = self.temps.len();
        let bk0 = self.bk.stmt_temps.len();
        // (a bool holds nothing: what the condition reads does not flow into the if's value, `if *k > 1 { &[1] } else
        // { &[2] }` holds nothing of k)
        self.bk_frame();
        let cr = self.expr(cond, Some(Ty::Bool));
        self.bk_frame_end_quiet();
        let (c, ct) = cr?;
        self.same(SP, ct, Ty::Bool)?;
        let Some(c) = c else {
            return Ok((None, Ty::Never));
        };
        self.drop_temps(t0);
        self.bk_temps_end(bk0);
        let then_blk = self.b.create_block();
        let else_blk = self.b.create_block();
        let merge = self.b.create_block();
        self.b.ins().brif(c, then_blk, &[], else_blk, &[]);

        let mut result_ty: Option<Ty> = None;
        let mut param: Option<Value> = None;
        let plain = self.is_plain_init(e);
        if expected.is_none() || plain {
            self.branches_meet(e)?;
        }
        let inferred = plain && self.met(e).is_none();
        // (the `&str` / `&[T]` both branches are coerced to, as for a match's arms)
        let expected = if self.ann_init == 0 && matches!(expected, Some(Ty::Fn(pointer)) if pointer.is_unsafe)
            && let Some(Stmt::Expr(then, false)) = then_branch.stmts.last()
            && let Some(otherwise) = else_branch.as_deref()
        {
            self.closures_lub(&[then, super::borrowck::value_tail(otherwise)]).or(expected)
        } else {
            expected
        };
        let expected = expected.or_else(|| {
            let other = else_branch.as_deref()?;
            self.branch_common(e).or_else(|| {
                let Stmt::Expr(then, false) = then_branch.stmts.last()? else { return None };
                if !matches!(strip_paren(then), Expr::Ref(..)) { return None; }
                let mut tails = vec![then];
                let mut tail = other;
                while let Expr::If(_, block, Some(next)) = strip_paren(tail) {
                    let Stmt::Expr(value, false) = block.stmts.last()? else { return None };
                    tails.push(value);
                    tail = next;
                }
                tails.push(super::borrowck::value_tail(tail));
                self.borrowed_lub(&tails)
            })
        });

        self.b.switch_to_block(then_blk);
        let kv0 = self.known_var.clone();
        self.bk.block_hint = hint;
        let (tv, tt) = self.block(then_branch, expected)?;
        // (`if c { false }` with no `else`, where no value is wanted: the block must be `()`, at its tail as rustc
        // points (E0308); where one is wanted, E0317 below)
        if else_branch.is_none() && expected.is_none_or(|t| t == Ty::Unit) && !matches!(tt, Ty::Unit | Ty::Never) && self.user_code {
            let at = block_end_pos(then_branch);
            if at.line != 0 {
                let t = self.prog.tn(tt).replace('#', "");
                return Err(self.at(at, format!("mismatched types: expected `()`, found `{t}`")));
            }
        }
        let (tv, tt) = self.coerce_first_branch(e, tv, tt, result_ty, expected);
        self.finish_arm(tv, tt, merge, &mut result_ty, &mut param, SP)?;
        let kv_then = self.branch_facts(kv0.clone(), tt);

        self.b.switch_to_block(else_blk);
        // In `break if c { break x } else { y }`, lowering x
        // established the exit parameter that y must also supply.
        let expected = if self.break_if.0 == e as *const Expr as usize {
            self.loops[self.break_if.1].val.or(expected)
        } else {
            expected
        };
        let (ev, et) = match else_branch {
            Some(e) => {
                // Without a contextual tuple type each arm constructs its
                // own tuple. An unsizing coercion cannot be introduced
                // inside a completed tuple when joining the arms.
                if self.user_code && expected.is_none() && let Ty::Struct(tuple) = tt
                    && self.prog.is_tuple(self.prog.base_of(tuple))
                    && let Expr::Tuple(fields) = super::borrowck::value_tail(e)
                    && self.prog.structs[tuple as usize].args.iter().zip(fields).any(|(t, v)| {
                        matches!(t, Ty::Ref(_, target) if matches!(**target, Ty::Slice(_)))
                            && matches!(strip_paren(v), Expr::Ref(_, x) if matches!(strip_paren(x), Expr::Array(_) | Expr::Repeat(..)))
                    })
                {
                    return Err(self.at(branch_pos(e), format!("`if` and `else` have incompatible types: expected `{}`, found a tuple containing an array reference (E0308)", self.prog.tn(tt))));
                }
                if expected.is_none() || inferred {
                    self.same_within(e, result_ty)?;
                }
                // (an annotation's holes the then branch filled: the else branch is checked against them)
                if !(super::borrowck::hint_holed(&hint) && !super::borrowck::block_gives_no_type(then_branch, tt)) {
                    self.bk_give_hint(&hint);
                }
                let expected = result_ty.or(expected).filter(|&ty| {
                    !infer_future || !matches!(ty, Ty::Struct(id) if self.prog.is_async_fut(id))
                });
                self.expr(e, expected)?
            }
            None => (None, Ty::Unit),
        };
        // (a mismatch is the else branch's, at its tail as rustc points; with no else, at the `if` (E0317))
        let at = else_branch.as_deref().map_or(SP, branch_pos);
        self.finish_arm(ev, et, merge, &mut result_ty, &mut param, at)?;
        self.merge_facts(kv_then, et);

        self.b.switch_to_block(merge);
        match result_ty {
            None => Ok((None, Ty::Never)),
            Some(t) => Ok((param, t)),
        }
    }

    // A macro expansion may have no entry in the inference table. A
    // slice among shared borrows supplies the coercion target for &Vec.
    fn borrowed_lub(&self, es: &[&Expr]) -> Option<Ty> {
        if es.len() < 2 || !matches!(strip_paren(es[0]), Expr::Ref(..)) { return None; }
        let mut slice = None;
        let mut vec_elem = None;
        for e in es {
            match self.peek(e)? {
                t @ Ty::Ref(false, Ty::Slice(_)) => slice = Some(t),
                Ty::Ref(false, Ty::Struct(s)) if self.std_struct_name(*s) == "Vec" => {
                    vec_elem = self.prog.structs[*s as usize].args.first().copied();
                }
                Ty::Ref(_, Ty::Struct(_) | Ty::Str) => return self.str_refs_lub(es),
                _ => return None,
            }
        }
        slice.filter(|t| matches!(t, Ty::Ref(_, Ty::Slice(el)) if Some(**el) == vec_elem))
    }

    /// The string or slice reference that type inference selected for a match or an `if`.
    /// Each branch, including the first, is lowered with this common type.
    pub(crate) fn branch_common(&self, e: &Expr) -> Option<Ty> {
        // (the inference's own record of the expression, not peek's: it is asked of every if and match)
        self.met(e).or_else(|| self.lets.get(&(e as *const Expr as usize)).copied().filter(|t| matches!(t, Ty::Ref(false, Ty::Str) | Ty::Ref(_, Ty::Slice(_)))))
    }

    /// The type to which the branches of e, or its elements, are coerced where they are not all of one (the inference's
    /// record_meeting)
    pub(crate) fn met(&self, e: &Expr) -> Option<Ty> {
        self.lets.get(&crate::ast_infer::met_key(e)).copied()
    }

    /// An if or a match of which nothing is expected, whose branches end in others: the branches of each meet by
    /// themselves, `if a { d } else if b { Box::new(1) } else { Box::new("x") }` with `d: Box<dyn Debug>` is an error at
    /// the last one. Lowering them with the first one's type expected would coerce both to it
    pub(crate) fn branches_meet(&self, e: &Expr) -> R<()> {
        if !self.user_code || !self.lets.contains_key(&crate::ast_infer::ANY_APART) {
            return Ok(());
        }
        self.branches_apart(super::borrowck::value_tail(e), 0)
    }

    #[cold]
    #[inline(never)]
    fn branches_apart(&self, e: &Expr, depth: u32) -> R<()> {
        let branch = |b: &Expr| {
            self.branches_apart(super::borrowck::value_tail(b), depth + 1)?;
            match (self.lets.get(&crate::ast_infer::apart_key(b)), self.peek(super::borrowck::value_tail(b))) {
                (Some(&met), Some(own)) => self.same(branch_pos(b), own, met),
                _ => Ok(()),
            }
        };
        match strip_paren(e) {
            _ if depth > 64 => Ok(()),
            Expr::If(_, then, otherwise) => {
                if let Some(Stmt::Expr(tail, false)) = then.stmts.last() {
                    self.branches_apart(super::borrowck::value_tail(tail), depth + 1)?;
                }
                otherwise.as_deref().map_or(Ok(()), branch)
            }
            Expr::Match(_, arms) => arms.iter().try_for_each(|arm| branch(&arm.body)),
            _ => Ok(()),
        }
    }

    /// The elements of an array of which nothing is expected: each after the first is checked with its type as a hint,
    /// which the argument of a `Box::new` takes. `[Box::new(1u8), d, Box::new("x")]` with `d: Box<dyn Debug>` is an error
    /// at `"x"`
    pub(crate) fn elements_hinted(&self, array: &Expr) -> R<()> {
        match array {
            Expr::Array(elements) if self.user_code && self.lets.contains_key(&crate::ast_infer::ANY_APART) => self.makers_hinted(elements),
            _ => Ok(()),
        }
    }

    #[cold]
    #[inline(never)]
    fn makers_hinted(&self, elements: &[Expr]) -> R<()> {
        for element in elements {
            if let Some(&hint) = self.lets.get(&crate::ast_infer::apart_key(element))
                && let Some(arg) = crate::ast_infer::pointer_made_of(element)
                && let Some(own) = self.peek(arg)
            {
                self.same(expr_start(arg), own, hint)?;
            }
        }
        Ok(())
    }

    /// A branch after the first, which gives an `Option<&dyn Debug>` where nothing around expects one: a `Some(&1u8)` is
    /// an `Option<&u8>`, as no coercion reaches into a type. Lowering the branch with the first one's type expected
    /// would make its parts that type's
    pub(crate) fn same_within(&mut self, branch: &Expr, first: Option<Ty>) -> R<()> {
        let Some(first @ Ty::Struct(sid)) = first else { return Ok(()) };
        if !self.user_code || self.prog.structs[sid as usize].args.is_empty() || self.is_std_pointer(sid) {
            return Ok(());
        }
        let own = self.peek(super::borrowck::value_tail(branch));
        match own {
            Some(own @ Ty::Struct(_)) if super::p2_call::would_coerce(self.prog, own, first, 0) => self.same(branch_pos(branch), own, first),
            _ => Ok(()),
        }
    }

    /// Whether e, an if or a match, is what a `let` without a type is given: the type expected of it is then the
    /// inference's, no context's
    pub(crate) fn is_plain_init(&self, e: &Expr) -> bool {
        self.bk.plain_init == e as *const Expr as usize
    }

    /// Whether sid is std's Rc, Arc, one of their Weak, or Pin: these coerce to one another by what they point to
    fn is_std_pointer(&self, sid: u32) -> bool {
        self.prog.is_prelude_pin(sid) || matches!(self.std_struct_name(sid), "Rc" | "Arc" | "__RcWeak" | "__ArcWeak")
    }

    /// A first branch's value, coerced to the reference expected of the match / if where it derefs to it: `Owned(s) =>
    /// s` with `s: &Box<String>` in a fn returning `&str` (target-lexicon's CustomVendor::as_str). The branches after
    /// are coerced to the type it gives, in finish_arm. A reference to a box, to the one to its value that inference gave
    /// e, the match / if, where another branch is one (`if let E::F(next) = e { next } else { e }`)
    pub(crate) fn coerce_first_branch(&mut self, e: &Expr, v: Option<Value>, t: Ty, result_ty: Option<Ty>, expected: Option<Ty>) -> (Option<Value>, Ty) {
        let joined = || matches!(t, Ty::Ref(_, Ty::Box(_))).then(|| self.lets.get(&(e as *const Expr as usize)).copied()).flatten();
        match (result_ty, expected.or_else(joined)) {
            (None, Some(want @ Ty::Ref(..))) if t != want && self.deref_coerces_to(t, want) => self.deref_coerce(v, t, want),
            _ => (v, t),
        }
    }

    pub(crate) fn finish_arm(
        &mut self,
        v: Option<Value>,
        t: Ty,
        merge: Block,
        result_ty: &mut Option<Ty>,
        param: &mut Option<Value>,
        span: Sp,
    ) -> R<()> {
        if t == Ty::Never {
            self.b.ins().trap(TrapCode::unwrap_user(1));
            return Ok(());
        }
        // (`&&T` where the arms are `&T`: the deref coercion, `Imp::Borrowed(x) => x` with x: &&[u8])
        let (v, t) = match *result_ty {
            Some(rt) if rt != t => self.deref_coerce(v, t, rt),
            _ => (v, t),
        };
        // (raw pointers to one type, `*mut T` in one arm and `*const T` in another: both `*const T`, as rustc's
        // coercion to the arms' common type (allocator-api2's `if .. { begin.cast::<u8>().wrapping_add(n).cast() } else
        // { begin.add(n) as *const T }`). The same pointer value either way)
        let t = match (*result_ty, t) {
            (Some(Ty::Ptr(rm, ri)), Ty::Ptr(m, i)) if ri == i && rm != m => {
                *result_ty = Some(Ty::Ptr(false, ri));
                Ty::Ptr(false, i)
            }
            (Some(Ty::Fn(previous)), Ty::Fn(current)) if previous.coerces_to(current) => {
                *result_ty = Some(t);
                t
            }
            _ => t,
        };
        match *result_ty {
            Some(rt) => self.same(span, t, rt)?,
            None => {
                *result_ty = Some(t);
                if let Some(ct) = clif_ty(t) {
                    *param = Some(self.b.append_block_param(merge, ct));
                }
            }
        }
        match v {
            Some(v) => self.b.ins().jump(merge, &[v]),
            None => self.b.ins().jump(merge, &[]),
        };
        Ok(())
    }
}

impl Cx<'_> {
    // --- enum values ------------------------------------------------------

    /// Builds an enum value by writing the tag and each field to a temporary. args is (field index, expression)
    pub(crate) fn variant_value(&mut self, sid: u32, vi: usize, args: &[(usize, &Expr)], expected: Option<Ty>) -> R<V> {
        let sid = self.prog.specialized_cow_variant(sid, expected)
            .or_else(|| {
                if self.prog.struct_index.get("Cow") != Some(&self.prog.base_of(sid)) {
                    return None;
                }
                let argument = args.first()?.1;
                // The argument's own type precedes an inferred slice coercion.
                let ty = self.peek_syn(argument).or_else(|| self.peek(argument))?;
                let infer_sized = self.adt_targs.as_ref().is_none_or(|types| types.iter().all(Option::is_none));
                self.prog.cow_variant_from_arg(sid, vi, expected, ty, infer_sized)
            })
            .unwrap_or(sid);
        let r = self.adt_value(sid, Some(vi), args, expected, SP, None, None);
        if let Ok((_, t)) = &r {
            if self.user_code && !self.prog.adt_signature_bounds.is_empty() {
                self.fn_items_for_adt_bounds(*t, Some(vi), args)?;
            }
            self.rg_variant(*t, vi, args);
        }
        r
    }

    /// A field such as Decoder<R> can determine the target of reader.into()
    /// before R is known. Infer only a unique concrete target from From impls.
    fn field_into_target(&mut self, field: Ty, expr: &Expr, sol: &[Option<Ty>]) -> Option<Ty> {
        let Expr::MethodCall(receiver, method, generics, args, _) = strip_paren(expr) else { return None };
        if method != "into" || !generics.is_empty() || !args.is_empty() { return None; }
        let source = self.peek(receiver)?;
        if self.inherent_into_on(source) { return None; }
        self.adt_conversion_target(source, field, sol)
    }

    /// A field or an Into bound can give the target's constructor
    /// before its type arguments are determined by the source.
    pub(crate) fn adt_conversion_target(&self, source: Ty, field: Ty, sol: &[Option<Ty>]) -> Option<Ty> {
        let Ty::Struct(sid) = field else { return None };
        let prog = self.prog;
        if prog.has_param(source) || prog.user_traits.contains("From") || prog.user_traits.contains("Into") { return None; }
        let base = prog.base_of(sid);
        let fits = |ty| prog.match_ty_exact(field, ty, &mut sol.to_vec());
        let mut choice = (matches!(source, Ty::Struct(s) if prog.base_of(s) == base) && fits(source)).then_some(source);
        // Include explicit Into impls as well as the blanket impl via From.
        for tr in ["From", "Into"] {
            'candidate: for &(owner, ref args, count) in prog.impl_targs.get(tr).into_iter().flatten() {
                let &[arg] = args.as_slice() else { continue };
                let (input, target) = if tr == "From" { (arg, owner) } else { (owner, arg) };
                if !matches!(target, Ty::Struct(s) if prog.base_of(s) == base) { continue; }
                let mut params = vec![None; count];
                if !prog.match_ty_exact(input, source, &mut params) { continue; }
                let mut dest = prog.partial_subst(target, &params);
                if prog.has_param(dest) && let Ty::Struct(d) = dest
                    && let Some(bounds) = prog.adt_signature_bounds.get(&base)
                {
                    let args = &prog.structs[d as usize].args;
                    let mut slots: Vec<_> = args.iter().map(|&t| (!prog.has_param(t)).then_some(t)).collect();
                    for (i, b) in bounds {
                        if let Some(Some(ty)) = slots.get(*i)
                            && b.split_once('<').is_some_and(|(tr, _)| tr.trim() == "IntoIterator")
                            && !prog.user_traits.contains("IntoIterator")
                        {
                            let item = prog.std_into_iter_assoc(*ty, "Item");
                            if item.is_none() && !prog.implements(*ty, "Iterator") && !prog.implements(*ty, "IntoIterator") {
                                continue 'candidate;
                            }
                        }
                    }
                    self.sol_from_adt_bounds(base, &mut slots);
                    for (&ty, got) in args.iter().zip(slots) {
                        if let Some(got) = got && !prog.match_ty_exact(ty, got, &mut params) {
                            continue 'candidate;
                        }
                    }
                    dest = prog.partial_subst(target, &params);
                }
                if prog.has_param(dest) { return None; }
                if !fits(dest) { continue; }
                if choice.is_some_and(|prev| prev != dest) { return None; }
                choice = Some(dest);
            }
        }
        choice
    }

    /// Builds a struct (vi = None) / enum variant (vi = Some) value in a temporary. args is (field index,
    /// expression). A generic definition gets its instance from the expected type, then from the argument types
    pub(crate) fn adt_value(
        &mut self, base: u32, vi: Option<usize>, args: &[(usize, &Expr)], expected: Option<Ty>, span: Sp,
        mut field_sources: Option<&mut Vec<Vec<borrowck::Src>>>,
        record_alias: Option<(u32, usize)>,
    ) -> R<V> {
        if !self.rg.on && !self.prog.adt_regions.is_empty() {
            self.rg_adt_on(self.prog.base_of(base));
        }
        // (the `Err(..)` of `Err(..)?`, not a literal in its fields)
        let try_fallback = std::mem::take(&mut self.try_ok_fallback);
        // (an unannotated `let`'s initializer (`let p = P(v);`): its expected type is only what inference found)
        let let_hint = std::mem::take(&mut self.bk.exp_hint);
        let hint_ann = if let_hint { self.bk.hint_ann_next.take() } else { None };
        // (where the return value is written: not passed to calls inside the field expressions)
        let hint = self.dst_hint.take();
        // (nor the object a `Box::new(..)` argument is coerced to: that binds the boxed value's own type, not a call's
        // in its fields, `Box::new(W(iter::empty()))` as `Box<dyn Iterator<Item = Option<u8>>>`)
        self.unsize_to = None;
        let fields_of = |this: &Self, sid: u32| -> Vec<(String, Ty, u32)> {
            let sd = &this.prog.structs[sid as usize];
            match vi {
                Some(vi) => sd.variants[vi].fields.clone(),
                None => sd.fields.clone(),
            }
        };
        let bdef = &self.prog.structs[base as usize];
        let n_gen = bdef.generics.len();
        let mut gen_fields = fields_of(self, self.prog.base_of(base));
        let alias_pattern = match record_alias {
            Some((sid, _)) => {
                let targs = &self.prog.structs[sid as usize].args;
                for (_, ty, _) in &mut gen_fields {
                    *ty = self.prog.subst(*ty, targs);
                }
                Some(Ty::Struct(sid))
            }
            None => None,
        };
        let mut inst = if n_gen == 0 {
            Some(base)
        } else {
            match expected {
                // (an unsized instance (`Wrap<[u8]>`) is no value's type: the fields decide, and the value is coerced)
                // (nor the generic definition itself, which inference gives when it found no arguments
                // (`S { f: Box::new(F) }` with `f: Box<dyn X<T>>`), when the fields' types name the parameters; a unit
                // variant's (`Register::<0>::Field1`) has none)
                Some(Ty::Struct(e))
                    if self.prog.base_of(e) == self.prog.base_of(base)
                        && (self.prog.structs[e as usize].base.is_some() || fields_of(self, e).iter().all(|f| !self.prog.has_param(f.1)))
                        && !self.prog.has_param(Ty::Struct(e))
                        && !Ty::Struct(e).is_dst_struct()
                        // (nor one with an unsized argument deeper in its last field, `NoDrop<dyn Tr>` of `struct
                        // NoDrop<T: ?Sized>(ManuallyDrop<T>)` (syn): the fields decide, and the value is coerced. Not
                        // behind a pointer, `Foo<[Bar]>` of `struct Foo<'a, B: ?Sized>(&'a B)`, which is sized)
                        && !(vi.is_none()
                            && gen_fields.last().is_some_and(|f| self.prog.has_param(f.1))
                            && self.prog.structs[e as usize].args.iter().any(|a| matches!(a, Ty::Dyn(_) | Ty::Slice(_) | Ty::Str))
                            && fields_of(self, e).last().is_some_and(|f| match f.1 {
                                Ty::Struct(sid) => !self.prog.structs[sid as usize].is_enum,
                                Ty::Dyn(_) | Ty::Slice(_) | Ty::Str => true,
                                _ => false,
                            })) =>
                {
                    Some(e)
                }
                _ => None,
            }
        };
        let written = self.adt_targs.take().filter(|t| t.len() == n_gen);
        let mut sol = written.unwrap_or_else(|| vec![None; record_alias.map_or(n_gen, |(_, arity)| arity)]);
        // A partially specified variant type still fixes arguments
        // absent from the fields of this particular variant.
        if inst.is_none() && alias_pattern.is_none() && vi.is_some()
            && let Some(Ty::Struct(s)) = expected && self.prog.base_of(s) == self.prog.base_of(base)
            && has_hole(self.prog, Ty::Struct(s))
        {
            for (slot, &arg) in sol.iter_mut().zip(&self.prog.structs[s as usize].args) {
                if slot.is_none() && !self.prog.has_param(arg) {
                    *slot = Some(arg);
                }
            }
        }
        if let (Some(pattern), Some(instance)) = (alias_pattern, inst) {
            let mut inferred = sol.clone();
            if !self.prog.match_ty_exact(pattern, Ty::Struct(instance), &mut inferred) {
                inst = None;
            }
        }
        let mut vals = vec![];
        // (the type arguments the fields before have given, where the expected type is only a hint)
        let mut hint_sol = (let_hint && inst.is_some()).then(|| sol.clone());
        // (an annotation with holes, `let o: (&mut u8, _) = (v, w);`: its written arguments are known, a hole is not.
        // Of another shape (an alias, a coercion), no hint)
        if let (Some(hs), Some(a)) = (&mut hint_sol, hint_ann) {
            if let Some(pattern) = alias_pattern {
                let mut annotated = hs.clone();
                if !has_hole(self.prog, a) && self.prog.match_ty_exact(pattern, a, &mut annotated) {
                    *hs = annotated;
                }
            } else {
                match a {
                    Ty::Struct(a) if self.prog.base_of(a) == self.prog.base_of(base) && self.prog.structs[a as usize].args.len() == n_gen => {
                        for (h, &x) in hs.iter_mut().zip(&self.prog.structs[a as usize].args) {
                            if x != Ty::Param(crate::program::HOLE) {
                                h.get_or_insert(x);
                            }
                        }
                    }
                    Ty::Param(crate::program::HOLE) => {}
                    _ => hint_sol = None,
                }
            }
        }
        if inst.is_none() && alias_pattern.is_none() && sol.iter().any(Option::is_none)
            && let Some(bounds) = self.prog.adt_self_bounds.get(&self.prog.base_of(base))
        {
            for tr in bounds {
                if let Some(args) = self.infer_from_self_bound(self.prog.base_of(base), tr, &sol) {
                    sol.iter_mut().zip(args).for_each(|(param, t)| *param = Some(t));
                    break;
                }
            }
        }
        // Before the aggregate exists, each initialized field is an
        // independent temporary. Keep it live across later early exits.
        let mut prefix = Vec::new();
        let mut last_exit = None;
        for &(fi, e) in args {
            let exp = match inst {
                Some(i) => Some(fields_of(self, i)[fi].1),
                None => {
                    // Resolve a field's trait parameters before lowering the
                    // unsizing coercion, while its source type is still known.
                    let field = gen_fields[fi].1;
                    if let Ty::Ref(_, Ty::Dyn(object)) | Ty::Box(Ty::Dyn(object)) = field
                        && self.prog.has_param(field) && sol.iter().any(Option::is_none)
                    {
                        let inner = match (field, strip_paren(e)) {
                            (Ty::Box(_), Expr::Call(_, args)) if super::p2_call::is_box_new(e) && args.len() == 1 => self.peek(&args[0]),
                            (Ty::Ref(..), Expr::Ref(_, value)) => self.peek(value),
                            _ => match (field, self.peek(e)) {
                                (Ty::Ref(..), Some(Ty::Ref(_, x))) | (Ty::Box(_), Some(Ty::Box(x))) => Some(*x),
                                _ => None,
                            },
                        };
                        if let Some(x) = inner && !matches!(x, Ty::Dyn(_)) {
                            self.prog.dyn_coerced_args(object, x, &mut sol);
                        }
                    }
                    Some(self.prog.dyn_unmarked(self.prog.partial_subst(field, &sol))).filter(|&t| !self.prog.has_param(t))
                        .or_else(|| self.field_into_target(field, e, &sol))
                }
            };
            // (a field whose type is a type parameter not known yet (`P(v)`, `Some(v)`, `(v, 1)`, `P { t: v }` with
            // v: `&mut T`): no coercion site, so a `&mut` place there is moved, not reborrowed (E0382 when it is used
            // after), as an argument for a type parameter of a fn is. Also where the expected type is an unannotated
            // `let`'s, which inference found: no coercion to it)
            let param_field = if let Some(hint) = &hint_sol {
                matches!(self.prog.partial_subst(gen_fields[fi].1, hint), Ty::Param(_))
            } else {
                exp.is_none() && matches!(self.prog.partial_subst(gen_fields[fi].1, &sol), Ty::Param(_))
            };
            let moved = self.bk_on() && param_field && matches!(strip_paren(e), Expr::Path(..) | Expr::Field(..));
            if moved {
                self.bk.move_mut_next = true;
                self.bk.move_mut_hint = exp.is_some();
            }
            // (nor for what such a field holds: `(Box::new(v), 1)`, `Some(P(v))`)
            self.bk.hint_next = param_field;
            if param_field {
                self.bk.hint_ann_next = None;
            } else if let Some(hint) = &hint_sol {
                // (nor where the annotation gives the field's type with holes: `let o: Option<Rc<_>> = Some(Rc::new(v));`)
                let ft = self.prog.partial_subst(gen_fields[fi].1, hint);
                if has_hole(self.prog, ft) {
                    self.bk.hint_next = true;
                    self.bk.hint_ann_next = Some(ft);
                }
            }
            if field_sources.is_some() {
                self.bk_frame();
            }
            let temps = self.temps.len();
            let (v, vt) = self.expr(e, exp)?;
            if vt == Ty::Never {
                if field_sources.is_some() {
                    self.bk_frame_end();
                }
                return Ok((None, Ty::Never));
            }
            // The initialized operands belong to the aggregate expression.
            // Temporaries borrowed by completed fields live until the statement.
            if self.cleanup_head.is_some() && self.temps.len() > temps && !prefix.is_empty() {
                self.prioritize_prefix(&prefix);
            }
            if let Some(hint) = &mut hint_sol {
                self.prog.match_ty(gen_fields[fi].1, vt, hint);
            }
            // (a field's value is a coercion site: a place of a `&mut` where a reference is expected is reborrowed, and
            // the value holds the loan (`S { f: x }` with `f: &i32`, then `*x = 1` while it lives, E0506))
            if let (Some(w @ Ty::Ref(..)), false) = (exp, moved) {
                self.bk_reborrow_let(e, w);
            }
            if let Some(sources) = field_sources.as_mut() {
                sources.push(self.bk_frame_end());
            }
            if inst.is_none() {
                self.prog.match_ty(gen_fields[fi].1, vt, &mut sol);
            }
            if vals.len() + 1 < args.len() && let Some(value) = v && self.needs_drop(vt) {
                let last = *last_exit.get_or_insert_with(|| args.iter().rposition(|(_, e)| Self::may_leave(e)).unwrap_or(0));
                if self.cleanup_head.is_some() || vals.len() < last {
                    let index = self.temps.len();
                    if self.own_temp(value, vt).is_some() {
                        prefix.push(index);
                    }
                }
            }
            // (a field's value of the wrong type: at the value (the field's name when shorthand), as rustc points)
            vals.push((fi, v, vt, expr_start(e)));
        }
        self.finish_prefix(prefix);
        if inst.is_none() && alias_pattern.is_none() && sol.iter().any(Option::is_none) && !self.prog.adt_signature_bounds.is_empty() {
            self.sol_from_adt_bounds(self.prog.base_of(base), &mut sol);
        }
        let inst = match inst.take() {
            Some(i) => i,
            None if let Some(pattern) = alias_pattern => {
                let ty = self.prog.partial_subst(pattern, &sol);
                match ty {
                    Ty::Struct(sid) if !self.prog.has_param(ty) => sid,
                    _ => return err(span, "type annotations needed for struct alias (E0282)"),
                }
            }
            None => match sol.iter().copied().collect::<Option<Vec<Ty>>>() {
                Some(targs) => self.prog.instantiate(self.prog.base_of(base), targs).or_else(|e| err(span, e))?,
                // (the check again of a fn whose first stopped here: `!` for what nothing decides, see acg's compile)
                None if crate::acg::infer_fallback() => {
                    let targs = sol.iter().map(|t| t.unwrap_or(Ty::Never)).collect();
                    self.prog.instantiate(self.prog.base_of(base), targs).or_else(|e| err(span, e))?
                }
                // (`Err(e)?` whose output nothing decides: `()`, see try_fallback_hint)
                None if try_fallback
                    && sol.len() == 2
                    && sol[1].is_some()
                    && self.prog.struct_index.get("Result") == Some(&self.prog.base_of(base)) =>
                {
                    let targs = vec![sol[0].unwrap_or(Ty::Unit), sol[1].unwrap()];
                    self.prog.instantiate(self.prog.base_of(base), targs).or_else(|e| err(span, e))?
                }
                None => {
                    // (first a bound of a parameter that the values decide, which they do not meet: `Wrapper(t)` of a
                    // `struct Wrapper<T: Wf<Assoc = U>, U>(T)` with an unbounded `t: T` is E0277 at `t`, as rustc
                    // reports it (methods/bad-wf-when-selecting-method))
                    if self.user_code && self.inline_depth == 0 {
                        let p = self.prog;
                        let args: Vec<Ty> = sol.iter().enumerate().map(|(i, t)| t.unwrap_or(Ty::Param(i as u8))).collect();
                        if let Some(unmet) = self.unmet_bound_of(p.base_of(base), &args) {
                            let at = vals.iter().find(|(fi, ..)| gen_fields.get(*fi).is_some_and(|f| names_param(p, f.1, unmet.param, 0)));
                            return match at {
                                Some(&(.., at)) => Err(self.at(at, unmet.message)),
                                None => err(span, unmet.message),
                            };
                        }
                    }
                    let n = &self.prog.structs[base as usize].name;
                    return err(span, format!("type annotations needed for `{n}<..>`"));
                }
            },
        };
        let def = &self.prog.structs[inst as usize];
        let variant = match vi {
            Some(vi) => match def.variants.get(vi) {
                Some(variant) => Some(variant),
                // Unresolved associated types can leave a generic instance without variants.
                None => return err(span, format!("cannot determine the layout of `{}`", def.name)),
            },
            None => None,
        };
        let t = Ty::Struct(inst);
        // Even a fieldless constructor has to obey the enum's generic parameter bounds.
        // A struct constructor also needs storage for a sized value before any coercion.
        if self.user_code && self.inline_depth == 0 {
            let bad = self.prog.sized_wf(t, 0).or_else(|| self.prog.maybe_unsized(t).then_some(t));
            if let Some(bad) = bad {
                let name = crate::traits::display_ty(self.prog, bad);
                return err(span, format!("the size for values of type `{name}` cannot be known at compilation time (E0277)"));
            }
            // (and a bound of its parameters that its arguments do not meet: `W(1u8)`, `W { t }` or `E::A(t)` with
            // `struct W<T: Wf>`, of a u8 without the impl or an unbounded `t: T` (E0277))
            // (at the start of the first field's value whose type names the parameter, where rustc points: `&mut n`
            // of `C { value: &mut n }`. Not a union's, which rustc reports at its path, as struct_lit's check of the
            // Copy parameters does (`U { a: Rc::new(0u32) }` of a `union U<T: Copy>`))
            if (self.prog.unions.is_empty() || !self.prog.unions.contains(&self.prog.structs[self.prog.base_of(inst) as usize].name))
                && let Some(unmet) = self.unmet_adt_bound(t, 0)
            {
                let (p, message) = (self.prog, unmet.message);
                let at = args.iter().find(|(fi, _)| unmet.base == p.base_of(inst) && gen_fields.get(*fi).is_some_and(|f| names_param(p, f.1, unmet.param, 0)));
                return match at {
                    Some((_, e)) => Err(self.at(expr_start(e), message)),
                    None => err(span, message),
                };
            }
            // The expected ADT may supply an argument before a field fixes
            // the input of a projection. Validate the final substitution too.
            if let Some((k, want, got)) = self.adt_output_mismatch(inst) {
                let message = format!("mismatched types: expected `{}`, found `{}`", self.prog.tn(want), self.prog.tn(got));
                if let Some((_, e)) = args.iter().find(|(fi, _)| gen_fields.get(*fi).is_some_and(|f| names_param(self.prog, f.1, k, 0))) {
                    return Err(self.at(expr_start(e), message));
                }
                return err(span, message);
            }
        }
        let a = match hint {
            Some(d) if t == self.ret => d,
            _ => self.temp_fresh(t),
        };
        let fields = if let Some((vi, variant)) = vi.zip(variant) {
            self.store_tag(a, inst, vi);
            &variant.fields
        } else {
            &def.fields
        };
        for (fi, v, vt, sp) in vals {
            // (a type whose fields are not known (of a placeholder's associated type): an error, not a panic)
            let Some(&(_, fty, off)) = fields.get(fi) else {
                return err(sp, format!("internal: `{}` has no field {fi}", self.prog.tn(t)));
            };
            // (`V(x)` with x: &&T into a &T field: deref coercion)
            let (v, vt) = self.deref_coerce(v, vt, fty);
            // A lifetime parameter in the field type belongs to the
            // ADT. Its instantiation is inferred from the initializer.
            let inferred = vt != fty && matches!(vt, Ty::Ref(_, Ty::Dyn(_)))
                && inferred_object_field_lifetime(self.prog, inst, vt, fty);
            if !inferred {
                self.same(sp, vt, fty)?;
            }
            self.write(Place::Mem(a, off as i32, fty), v);
        }
        Ok((Some(a), t))
    }

    // --- tuples, arrays, slices ------------------------------------------

    /// If `S<[T; N]>` can coerce to `S<[T]>` / `S<T>` to `S<dyn Tr>` (a struct whose last field is unsized),
    /// the pair's second half (the tail's element count N / T's vtable) and the unsized type
    /// (want may be generic (`&Fat<[T]>` for a parameter): it is matched into sol)
    pub(crate) fn unsize_tail_sol(&self, want: Ty, got: Ty, sol: &mut [Option<Ty>]) -> Option<(TailMeta, Ty)> {
        if !want.is_dst_struct() {
            return None;
        }
        let (m, u) = self.unsized_of(Some(want), got)?;
        let ok = if self.prog.has_param(want) { self.prog.match_ty(want, u, sol) } else { want == u };
        ok.then_some((m, u))
    }

    pub(crate) fn unsize_tail(&self, want: Ty, got: Ty) -> Option<TailMeta> {
        let mut sol = vec![None; 64];
        self.unsize_tail_sol(want, got, &mut sol).map(|x| x.0)
    }

    /// The pair for a value at v unsized by m: (v, N) or (v, the vtable)
    pub(crate) fn make_unsized(&mut self, v: Value, m: TailMeta, span: Sp) -> R<Value> {
        match m {
            TailMeta::Len(n) => Ok(self.make_fat(v, n)),
            TailMeta::Dyn(t, tr) => self.to_dyn(v, t, tr.as_str(), span),
        }
    }

    /// The last field's type of a struct instance (a symbolic one (`Fat<[T]>`) has no laid-out fields: from its
    /// definition's last field)
    pub(crate) fn struct_tail_of(&self, t: Ty) -> Option<Ty> {
        let Ty::Struct(s) = t else { return None };
        let d = &self.prog.structs[s as usize];
        if let Some(f) = d.fields.last() {
            return Some(f.1);
        }
        let b = &self.prog.structs[d.base? as usize];
        match b.fields.last()?.1 {
            Ty::Param(j) => d.args.get(j as usize).copied(),
            t if !self.prog.has_param(t) => Some(t),
            _ => None,
        }
    }

    /// got (`S<[T; N]>`, `S<T>`) unsized as want asks (`[T]` for an array, `dyn Tr` for a sized type, through
    /// nested structs' tails): (what the pair's second word is, the unsized type)
    fn unsized_of(&self, want: Option<Ty>, got: Ty) -> Option<(TailMeta, Ty)> {
        match (want, got) {
            (None | Some(Ty::Slice(_)), Ty::Array(e, n)) => return Some((TailMeta::Len(n as i64), Ty::Slice(e))),
            (Some(Ty::Dyn(tr)), t) if !t.is_unsized() => {
                return Some((TailMeta::Dyn(t, tr), Ty::Dyn(tr)));
            }
            _ => {}
        }
        let Ty::Struct(y) = got else { return None };
        if got.is_dst_struct() || self.prog.structs[y as usize].is_enum {
            return None;
        }
        let d = &self.prog.structs[y as usize];
        let base = d.base?;
        if want.is_some_and(|w| !matches!(w, Ty::Struct(x) if self.prog.base_of(x) == base)) {
            return None;
        }
        let (_, tail, _) = *d.fields.last()?;
        let (m, ut) = self.unsized_of(want.and_then(|w| self.struct_tail_of(w)), tail)?;
        // (the arguments that make the tail ut: from the definition's last field (`Foo<T>` in `Outer<T>`))
        let bl = self.prog.structs[base as usize].fields.last()?.1;
        let mut sol = vec![None; d.args.len()];
        if let Ty::Assoc(projection) = bl {
            // A projection cannot be inverted. Use the requested argument and
            // verify the instantiated tail and unchanged prefix below.
            let Ty::Param(i) = projection.base else { return None };
            let Ty::Struct(target) = want? else { return None };
            *sol.get_mut(i as usize)? = Some(*self.prog.structs[target as usize].args.get(i as usize)?);
        } else if !self.prog.match_ty(bl, ut, &mut sol) {
            return None;
        }
        let args: Vec<Ty> = d.args.iter().zip(&sol).map(|(&a, s)| s.unwrap_or(a)).collect();
        if args == d.args {
            return None;
        }
        let id = self.prog.instantiate(base, args).ok()?;
        let u = Ty::Struct(id);
        // (only the tail may change: a parameter the tail mentions is not to be used by another field
        // (`struct Foo<T: ?Sized>(Box<T>, T)`, E0308 in rustc))
        let uf = &self.prog.structs[id as usize].fields;
        let k = d.fields.len() - 1;
        let same = uf.len() == d.fields.len() && uf[..k].iter().zip(&d.fields[..k]).all(|(a, b)| a.1 == b.1 && a.2 == b.2);
        (u.is_dst_struct() && same && uf[k].1 == ut).then_some((m, u))
    }

    pub(crate) fn make_fat(&mut self, ptr: Value, len: i64) -> Value {
        let l = self.b.ins().iconst(types::I64, len);
        self.make_fat_v(ptr, l)
    }

    /// Builds a (pointer, length) pair in a temporary and returns its address
    pub(crate) fn make_fat_v(&mut self, ptr: Value, len: Value) -> Value {
        let word_size = self.prog.pointer_size();
        let ss = self.b.create_stack_slot(word_size * 2, word_size);
        let a = self.b.ins().stack_addr(PTR, ss, 0);
        self.store_fat_parts(a, ptr, len);
        a
    }

    pub(crate) fn elem_addr(&mut self, base: Value, i: Value, elem: Ty) -> Value {
        let (size, _) = self.prog.size_align(elem);
        let off = self.b.ins().imul_imm_s(i, size as i64);
        self.b.ins().iadd(base, off)
    }

    /// Primitive integer methods observe the target width. General address arithmetic keeps its widened inputs.
    pub(crate) fn integer_method_overflow(&mut self, kind: u8, signed: bool, l: Value, r: Value, ty: Ty) -> (Value, Value) {
        if !self.stores_word_narrowly(ty) {
            return self.arith_ovf(kind, signed, l, r, ty);
        }
        let l = self.b.ins().ireduce(types::I32, l);
        let r = self.b.ins().ireduce(types::I32, r);
        let narrow_type = if signed { Ty::I32 } else { Ty::U32 };
        let (value, overflow) = self.arith_ovf(kind, signed, l, r, narrow_type);
        (self.scalar_from_storage(ty, PTR, types::I32, value), overflow)
    }

    /// (result, overflowed) of add (kind 0) / sub (1) / mul (2). 128 bit is built by hand (no Cranelift *_overflow)
    pub(crate) fn arith_ovf(&mut self, kind: u8, s: bool, l: Value, r: Value, t: Ty) -> (Value, Value) {
        if t.bits() < 128 {
            let ins = self.b.ins();
            let (value, overflow) = match (kind, s) {
                (0, true) => ins.sadd_overflow(l, r),
                (0, false) => ins.uadd_overflow(l, r),
                (1, true) => ins.ssub_overflow(l, r),
                (1, false) => ins.usub_overflow(l, r),
                (_, true) => ins.smul_overflow(l, r),
                (_, false) => ins.umul_overflow(l, r),
            };
            if !self.stores_word_narrowly(t) {
                return (value, overflow);
            }
            // Retain high bits of an already widened address so the Wasm memory checks can reject it.
            // For ordinary pointer-sized integers, also diagnose overflow at their 32-bit width.
            let (l, r, unsigned_value) = if s {
                let bias = 1i64 << 31;
                (self.b.ins().iadd_imm(l, bias), self.b.ins().iadd_imm(r, bias), self.b.ins().iadd_imm(value, bias))
            } else {
                (l, r, value)
            };
            let operands = self.b.ins().bor(l, r);
            let normal = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThanOrEqual, operands, u32::MAX as i64);
            let too_wide = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, unsigned_value, u32::MAX as i64);
            let target_overflow = self.b.ins().band(normal, too_wide);
            return (value, self.b.ins().bor(overflow, target_overflow));
        }
        if kind < 2 {
            let v = if kind == 0 { self.b.ins().iadd(l, r) } else { self.b.ins().isub(l, r) };
            let of = if !s {
                if kind == 0 { self.b.ins().icmp(IntCC::UnsignedLessThan, v, l) } else { self.b.ins().icmp(IntCC::UnsignedLessThan, l, r) }
            } else {
                let x = if kind == 0 { self.b.ins().bxor(l, v) } else { self.b.ins().bxor(l, r) };
                let y = if kind == 0 { self.b.ins().bxor(r, v) } else { self.b.ins().bxor(l, v) };
                let m = self.b.ins().band(x, y);
                let z = self.int_const(t, 0);
                self.b.ins().icmp(IntCC::SignedLessThan, m, z)
            };
            return (v, of);
        }
        // Multiplication: checks the product of the absolute values by 64-bit halves
        let zero = self.int_const(t, 0);
        let (ua, ub, neg) = if s {
            let an = self.b.ins().icmp(IntCC::SignedLessThan, l, zero);
            let bn = self.b.ins().icmp(IntCC::SignedLessThan, r, zero);
            let la = self.b.ins().ineg(l);
            let ra = self.b.ins().ineg(r);
            let ua = self.b.ins().select(an, la, l);
            let ub = self.b.ins().select(bn, ra, r);
            (ua, ub, Some(self.b.ins().bxor(an, bn)))
        } else {
            (l, r, None)
        };
        let (al, ah) = self.b.ins().isplit(ua);
        let (bl, bh) = self.b.ins().isplit(ub);
        let ah_nz = self.b.ins().icmp_imm_u(IntCC::NotEqual, ah, 0);
        let bh_nz = self.b.ins().icmp_imm_u(IntCC::NotEqual, bh, 0);
        let both = self.b.ins().band(ah_nz, bh_nz);
        let (c1, o1) = self.b.ins().umul_overflow(ah, bl);
        let (c2, o2) = self.b.ins().umul_overflow(al, bh);
        let (cross, o3) = self.b.ins().uadd_overflow(c1, c2);
        let hi = self.b.ins().umulhi(al, bl);
        let (_, o4) = self.b.ins().uadd_overflow(cross, hi);
        let mut of = self.b.ins().bor(both, o1);
        of = self.b.ins().bor(of, o2);
        of = self.b.ins().bor(of, o3);
        of = self.b.ins().bor(of, o4);
        let mag = self.b.ins().imul(ua, ub);
        let v = self.b.ins().imul(l, r);
        if let Some(neg) = neg {
            // |product| goes up to 2^127 if negative, 2^127 - 1 if positive
            let max = self.int_const(t, i128::MAX);
            let over_pos = self.b.ins().icmp(IntCC::UnsignedGreaterThan, mag, max);
            let one = self.int_const(t, 1);
            let max1 = self.b.ins().iadd(max, one);
            let over_neg = self.b.ins().icmp(IntCC::UnsignedGreaterThan, mag, max1);
            let over = self.b.ins().select(neg, over_neg, over_pos);
            of = self.b.ins().bor(of, over);
        }
        (v, of)
    }

    /// No inference record (a codegen-rebuilt node): the syntax types an expression of variables, fields, deref, parens
    pub(crate) fn peek_or_static(&self, e: &Expr) -> Option<Ty> {
        self.peek(e).or_else(|| self.static_ty(e))
    }

    pub(crate) fn static_ty(&self, e: &Expr) -> Option<Ty> {
        match e {
            Expr::Paren(p) => self.static_ty(p),
            Expr::Path(_, p) => self.lookup(ident_of(p)?).map(|(_, t)| t),
            Expr::Unary(op, x, _) if op == "*" => match self.static_ty(x)? {
                Ty::Ref(_, i) | Ty::Box(i) | Ty::Ptr(_, i) => Some(*i),
                _ => None,
            },
            Expr::Ref(m, x) => self.static_ty(x).map(|t| Ty::Ref(*m, intern(t))),
            Expr::Field(base, name, span) => {
                let Ty::Struct(sid) = self.strip_refs(self.static_ty(base)?) else { return None };
                if span.start != span.at && self.inaccessible_field_at(sid, name, span.at).is_some() {
                    return self.peek_syn(e);
                }
                if let Some((t, _)) = self.prog.field(sid, name) {
                    return Some(t);
                }
                // (a field behind Deref)
                let d = self.prog.std_method(sid, "deref")?;
                let Ty::Ref(_, Ty::Struct(ts)) = self.prog.sigs[d as usize].ret else { return None };
                self.prog.field(*ts, name).map(|(t, _)| t)
            }
            _ => None,
        }
    }

    /// If e is a value of a struct implementing Deref (not Vec, Box or String), `*e.deref_mut()` (else `*e.deref()`)
    pub(crate) fn user_deref(&self, e: &Expr) -> Option<Expr> {
        let Ty::Struct(sid) = self.peek(e)? else { return None };
        self.user_deref_sid(e, sid)
    }

    pub(crate) fn user_deref_sid(&self, e: &Expr, sid: u32) -> Option<Expr> {
        if self.vec_fields(sid).is_some() {
            return None;
        }
        // (the prelude's `Pin<&T>`: its `deref_mut` would borrow the pin itself mutably, where std's `Pin` has no
        // `DerefMut` for a shared pointer (`s.0.borrow_mut()` of `s: Pin<&S>` needs no `mut s`))
        let base = self.prog.base_of(sid);
        let shared_pin = self.prog.structs[base as usize].name == "Pin"
            && self.prog.struct_item.get(base as usize).is_none_or(|&i| i >= self.prog.prelude_from)
            && matches!(self.prog.structs[sid as usize].args.first(), Some(Ty::Ref(false, _)));
        // (a place read or borrowed shared is reached by `deref`, one written or borrowed `&mut` by `deref_mut`, as rustc
        // does: a Deref with effects counts them (`let _ = p.x;` calls `deref` once))
        let shared = shared_pin || !self.bk.place_mut && self.prog.std_method(sid, "deref").is_some();
        let m = if !shared && self.prog.std_method(sid, "deref_mut").is_some() { "deref_mut" } else { "deref" };
        let did = self.deref_impl_method(sid, m)?;
        if !matches!(self.prog.sigs[did as usize].ret, Ty::Ref(_, i) if !i.is_unsized()) {
            return None;
        }
        let d = Expr::Unary("*".into(), Box::new(self.deref_call(e, sid, m)), crate::parse::Span::default());
        // (the prelude's `Pin<P>` derefs to P, std's to P's target: `*self` of `self: Pin<&mut &[u8]>` is the `&[u8]`
        //  (tokio's `impl AsyncRead for &[u8]`), one more step through the reference or Box)
        let pin = self.prog.structs[base as usize].name == "Pin" && self.prog.struct_item.get(base as usize).is_none_or(|&i| i >= self.prog.prelude_from);
        if pin && matches!(self.prog.structs[sid as usize].args.first(), Some(Ty::Ref(..) | Ty::Box(_))) {
            return Some(Expr::Unary("*".into(), Box::new(paren(&d)), crate::parse::Span::default()));
        }
        Some(d)
    }

    /// `*e.deref()` (`*e.deref_mut()` for a mutable place) and what it reaches, for `e[i]` / `&e[a..]` of a struct with
    /// no indexing of its own whose Deref target has some (a program's `impl Deref for View` to a `Grid` with `impl
    /// Index<usize>` or to a `String`, the prelude's `RefMut<Grid>` of `c.borrow_mut()[1] = 9`): rustc's autoderef of
    /// the indexed value. Not a Vec, an Rc / Arc, a String or a Pin, which their own paths index
    pub(crate) fn deref_for_index(&self, e: &Expr, mutable: bool) -> Option<(Expr, Ty)> {
        let Ty::Struct(sid) = self.strip_refs(self.peek(e)?) else { return None };
        let base = self.prog.base_of(sid);
        if self.vec_fields(sid).is_some() || self.prog.std_method(sid, "index").is_some() || self.prog.std_method(sid, "index_mut").is_some()
            || self.prog.rc_receiver(Ty::Struct(sid)).is_some() || self.builtin_string(Ty::Struct(sid)) || self.prog.structs[base as usize].name == "Pin"
        {
            return None;
        }
        let target = self.deref_target(sid).filter(|t| !t.is_unsized())?;
        let m = if mutable && self.prog.std_method(sid, "deref_mut").is_some() { "deref_mut" } else { "deref" };
        Some((Expr::Unary("*".into(), Box::new(self.deref_call(e, sid, m)), crate::parse::Span::default()), target))
    }

    /// `x.deref()` / `x.deref_mut()` (mutable) of std's impls the prelude has no method for, as rustc's method probe
    /// takes them, where the trait is imported: of a `&X` / `&mut X`, X's own when X is a reference, a Box or a String
    /// (`&**x`), else the reference's, a `&X` again (`&*x`); of a Box<T> or a String, theirs (`&*x`). None where another
    /// method is the one the call takes (a struct's Deref impl or an inherent `deref`, a type parameter's bound, a
    /// blanket impl's method of the name) and where the type of x is not known
    /// With it, rustc's lint of the call when it is std's `<&T as Deref>::deref` (deref_lint): noop_method_call (1)
    /// of a `&T` (the call gives what it is given), suspicious_double_ref_op (2) of a `&&T` (a `&T`)
    pub(crate) fn std_deref_call(&mut self, recv: &Expr, mutable: bool) -> Option<(&'static Expr, u8)> {
        let (tr, m) = if mutable { ("DerefMut", "deref_mut") } else { ("Deref", "deref") };
        if self.prog.std_deref_hidden(tr) || self.prog.blanket_method(m).is_some() {
            return None;
        }
        let t = self.peek(recv)?;
        // (the one step of std's impl: Box<T>'s T, String's str, a reference's pointee; a `&T` has no DerefMut)
        let step = |t: Ty| -> Option<Ty> {
            match t {
                Ty::Box(y) => Some(*y),
                Ty::Ref(r, y) if r || !mutable => Some(*y),
                t if self.builtin_string(t) => Some(Ty::Str),
                _ => None,
            }
        };
        // (an X whose own methods have no `deref`: not one with a Deref impl, nor one whose methods zustc does not know)
        let plain = |x: Ty| match x {
            Ty::Struct(sid) => {
                !self.builtin_string(x) && self.prog.std_method(sid, "deref").is_none() && self.prog.std_method(sid, "deref_mut").is_none()
                    && self.deref_target(sid).is_none() && self.prog.rc_receiver(x).is_none() && self.vec_fields(sid).is_none()
                    && !self.prog.has_param(x) && self.prog.structs[self.prog.base_of(sid) as usize].name != "Pin"
            }
            Ty::Param(_) | Ty::Dyn(_) | Ty::Assoc(_) | Ty::Never | Ty::ConstArg(_) | Ty::Vec(_) => false,
            _ => !self.prog.has_param(x),
        };
        let mut lint = 0;
        let (steps, target) = match t {
            Ty::Ref(r, x) if r || !mutable => match step(*x).filter(|_| !matches!(*x, Ty::Ref(false, _)) || !mutable) {
                Some(y) => {
                    lint = if matches!(*x, Ty::Ref(..)) && !mutable { 2 } else { 0 };
                    (2, y)
                }
                None if plain(*x) => {
                    lint = if mutable { 0 } else { 1 };
                    (1, *x)
                }
                None => return None,
            },
            Ty::Ref(..) => return None,
            t => (1, step(t)?),
        };
        // (nor a type a placeholder of a library's generic fn is in: `v.deref_mut()` of a `&mut T` with `T: DerefMut`,
        // `b.deref()` of a `&B` with `B: ByteSlice` (whose supertrait is Deref) are the bound's impl, T's / B's own
        // (wasm-bindgen's Nullable::as_deref_mut, zerocopy's Ref::bytes))
        if self.prog.has_param(target) || self.prog.names_placeholder(t, 0) {
            return None;
        }
        // (nor what reaches a program's Deref through the references and Boxes: the lowering's own call of that impl,
        // `b.deref()` of a `&&Bytes` or a `Box<Bytes>` for `b.len()`, which the method call derefs to it)
        let mut inner = target;
        while let Ty::Ref(_, y) | Ty::Box(y) = inner {
            inner = *y;
        }
        if let Ty::Struct(sid) = inner
            && !self.builtin_string(inner)
            && (self.deref_target(sid).is_some() || self.prog.std_method(sid, "deref").is_some())
        {
            return None;
        }
        let target: &'static Ty = crate::types::intern(target);
        let mut x = paren(recv);
        // (`<&X as Deref>::deref(&r)` / `<&mut X as DerefMut>::deref_mut(&mut r)`: r itself borrowed, which the result
        // lives no longer than (E0515 of a parameter's `x.deref()` returned) and which deref_mut needs `mut`, as `&**(&r)`)
        let by_ref = steps == 1 && matches!(t, Ty::Ref(..));
        if by_ref {
            x = Expr::Paren(Box::new(Expr::Ref(mutable, Box::new(x))));
        }
        for _ in 0..steps + by_ref as usize {
            x = Expr::Unary("*".into(), Box::new(x), crate::parse::Span::default());
        }
        let e = self.keep_expr(Expr::Ref(mutable, Box::new(x)));
        self.lets.insert(e as *const Expr as usize, Ty::Ref(mutable, target));
        let Expr::Ref(_, b) = e else { return Some((e, lint)) };
        let mut x: &Expr = b;
        self.lets.insert(x as *const Expr as usize, *target);
        // (the `&r` written here has no record in the type inference: its type)
        while let Expr::Unary(_, y, _) = x {
            x = y;
        }
        if by_ref && let Expr::Paren(y) = x {
            let rt = Ty::Ref(mutable, crate::types::intern(t));
            self.lets.insert(x as *const Expr as usize, rt);
            self.lets.insert(&**y as *const Expr as usize, rt);
        }
        Some((e, lint))
    }

    /// The method m (`deref` / `deref_mut`) of sid's Deref / DerefMut impl, not an inherent method of that name, which
    /// a call `w.deref()` would take but rustc's overloaded deref (`w.f`, `*w`, `w[i]`) does not. The inherent one
    /// when there is no impl (the prelude's guards, whose `deref` is their own)
    pub(crate) fn deref_impl_method(&self, sid: u32, m: &str) -> Option<u32> {
        let tr = if m == "deref" { "Deref" } else { "DerefMut" };
        let base = &self.prog.structs[self.prog.base_of(sid) as usize].name;
        self.trait_candidate_where(&format!("{base}::{m}"), tr, |id| self.self_fits(id, Ty::Struct(sid))).or_else(|| self.prog.std_method(sid, m))
    }

    /// `e.deref()` / `e.deref_mut()` of an overloaded deref of e (of struct sid), or `Deref::deref(&e)` /
    /// `DerefMut::deref_mut(&mut e)` when an inherent method of the name, which the call would take, is there too
    /// A call of `deref_mut` that deref_call made: `x.deref_mut()`, or `DerefMut::deref_mut(&mut x)` where the type has
    /// an inherent `deref_mut` too
    pub(crate) fn is_deref_mut_call(e: &Expr) -> bool {
        match e {
            Expr::MethodCall(_, n, ..) => n == "deref_mut",
            Expr::Call(f, _) => matches!(&**f, Expr::Path(_, p) if p.segs.len() == 2 && p.segs[0].name == "DerefMut" && p.segs[1].name == "deref_mut"),
            _ => false,
        }
    }

    pub(crate) fn deref_call(&self, e: &Expr, sid: u32, m: &str) -> Expr {
        let name = format!("{}::{m}", self.prog.structs[self.prog.base_of(sid) as usize].name);
        let inherent = |id: u32| self.prog.sigs[id as usize].impl_trait.is_none() && self.self_fits(id, Ty::Struct(sid));
        let shadowed = self.prog.overloads.get(&name).is_some_and(|cs| cs.iter().any(|&c| inherent(c)))
            && self.deref_impl_method(sid, m).is_some_and(|id| self.prog.sigs[id as usize].impl_trait.is_some());
        if !shadowed {
            return mcall(paren(e), m, vec![]);
        }
        let seg = |n: &str| crate::parse::Seg { name: n.to_string(), args: vec![], fn_args: None, text: n.to_string() };
        let tr = if m == "deref" { "Deref" } else { "DerefMut" };
        let p = Path { call_origin: None, global: false, segs: vec![seg(tr), seg(m)], pos: Default::default() };
        // (`<W as Deref>::deref(&w)` of a type without arguments, which names the impl: the unqualified call is a method
        // call that can reach the target itself, a `str` (`w.len()` of `type Target = str`))
        let name = &self.prog.structs[self.prog.base_of(sid) as usize].name;
        let qualifier = (self.prog.structs[sid as usize].args.is_empty() && !name.contains("::")).then(|| {
            Box::new(crate::parse::Ty::Path(None, Path { call_origin: None, global: false, segs: vec![seg(name)], pos: Default::default() }))
        });
        Expr::Call(Box::new(Expr::Path(qualifier, p)), vec![Expr::Ref(m == "deref_mut", Box::new(paren(e)))])
    }

    /// Whether t has an Index of its own, or reaches one through the Derefs deref_for_index takes (`V<V<G>>` of
    /// `impl<T> Deref for V<T> { type Target = T; }`)
    pub(crate) fn index_through_deref(&self, t: Ty, depth: u32) -> bool {
        let Ty::Struct(sid) = t else { return false };
        if self.vec_fields(sid).is_some() {
            return false;
        }
        if self.prog.std_method(sid, "index").is_some() || self.prog.std_method(sid, "index_mut").is_some() {
            return true;
        }
        let base = self.prog.base_of(sid);
        depth < 8 && self.prog.rc_receiver(t).is_none() && !self.builtin_string(t) && self.prog.structs[base as usize].name != "Pin"
            && self.deref_target(sid).is_some_and(|target| !target.is_unsized() && self.index_through_deref(target, depth + 1))
    }

    /// Whether t is a String or a Vec, or reaches one through the Derefs deref_for_index takes, for `&t[a..]`
    fn range_through_deref(&self, t: Ty, depth: u32) -> bool {
        let Ty::Struct(sid) = t else { return false };
        if self.builtin_string(t) || self.vec_fields(sid).is_some() {
            return true;
        }
        let base = self.prog.base_of(sid);
        depth < 8 && self.prog.std_method(sid, "index").is_none() && self.prog.rc_receiver(t).is_none() && self.prog.structs[base as usize].name != "Pin"
            && self.deref_target(sid).is_some_and(|target| !target.is_unsized() && self.range_through_deref(target, depth + 1))
    }

    /// The error of a mutable borrow through a struct whose Deref target is itself a `&`, `d[0] = 1` of a `D<&Vec<u8>>`
    fn shared_target(&self, sid: u32, range: bool) -> Option<String> {
        if self.prog.deref_mut_of.is_empty() && self.guard_of(Ty::Struct(sid)).is_none() {
            return None;
        }
        let mut target = self.deref_once(Ty::Struct(sid))?;
        while let Ty::Box(i) = target {
            target = *i;
        }
        let Ty::Ref(false, shared) = target else { return None };
        // (`*d[0] = 1` of a slice of pointers writes what the element points to, not the slice)
        if !range && matches!(shared, Ty::Slice(Ty::Ptr(..) | Ty::Ref(..)) | Ty::Array(Ty::Ptr(..) | Ty::Ref(..), _)) {
            return None;
        }
        Some(format!("cannot borrow data in dereference of `{}` as mutable (E0596)", self.prog.tn(Ty::Struct(sid))))
    }

    /// What a value of type t (through references) derefs to in one step, where that is or derefs to a str or a String
    fn text_step(&self, t: Ty) -> Option<Ty> {
        self.deref_once(t).filter(|&target| self.indexes_text(target))
    }

    /// What `*x` of an x: t (through references) is: what a Box holds, and the target of a struct's Deref. Not a Vec's
    /// or a String's
    pub(crate) fn deref_once(&self, t: Ty) -> Option<Ty> {
        match self.strip_refs(t) {
            Ty::Box(i) => Some(*i),
            // (the prelude's `Pin<P>` derefs to P, std's to what P points to)
            Ty::Struct(sid) if self.std_struct_name(sid) == "Pin" => match self.prog.structs[sid as usize].args.first()? {
                Ty::Box(i) | Ty::Ref(_, i) => Some(**i),
                _ => self.deref_target(sid),
            },
            Ty::Struct(sid) if self.vec_fields(sid).is_none() && self.std_struct_name(sid) != "String" => self.deref_target(sid),
            _ => None,
        }
    }

    pub(crate) fn builtin_string(&self, t: Ty) -> bool {
        matches!(t, Ty::Struct(sid) if self.std_struct_name(sid) == "String")
    }

    pub(crate) fn is_string_deref(&self, e: &Expr) -> bool {
        matches!(strip_paren(e), Expr::Unary(op, inner, _) if op == "*"
            && self.peek(inner).is_some_and(|t| self.builtin_string(t)))
    }

    /// The trait method that takes `*x` to an unsized place, with its return type.
    pub(crate) fn unsized_deref_method(&self, e: &Expr, mutable: bool) -> Option<(&'static str, &'static str, Ty)> {
        self.unsized_deref_of(self.peek(e)?, mutable)
    }

    /// unsized_deref_method of a value of type t
    pub(crate) fn unsized_deref_of(&self, t: Ty, mutable: bool) -> Option<(&'static str, &'static str, Ty)> {
        let Ty::Struct(sid) = t else { return None };
        if self.vec_fields(sid).is_some() {
            return None;
        }
        let base = &self.prog.structs[self.prog.base_of(sid) as usize].name;
        let find = |name, tr| {
            let id = self.trait_candidate_where(&format!("{base}::{name}"), tr, |id| {
                self.self_fits(id, t) && matches!(self.prog.sigs[id as usize].ret, Ty::Ref(_, target) if target.is_unsized())
            })?;
            let sig = &self.prog.sigs[id as usize];
            if !self.prog.has_param(sig.ret) {
                return Some(sig.ret);
            }
            let mut sol = vec![None; sig.generics.len()];
            self.prog.match_ty(sig.self_ty?, t, &mut sol);
            Some(self.prog.partial_subst(sig.ret, &sol))
        };
        if mutable && let Some(ret) = find("deref_mut", "DerefMut") {
            return Some(("deref_mut", "DerefMut", ret));
        }
        find("deref", "Deref").map(|ret| ("deref", "Deref", ret))
    }

    /// The slice a range of a struct's own `Deref` to a sized sequence is: `[u8]` of an `impl Deref for Aligned64 {
    /// type Target = [u8; 64]; }` (blake3), `[Token]` of a `Target = Vec<Token>` (globset)
    pub(crate) fn sized_seq_deref_of(&self, sid: u32) -> Option<Ty> {
        let id = self.prog.std_method(sid, "deref")?;
        let sig = &self.prog.sigs[id as usize];
        if sig.impl_trait.as_deref() != Some("Deref") || self.prog.has_param(sig.ret) {
            return None;
        }
        match sig.ret {
            Ty::Ref(_, Ty::Array(element, _)) => Some(Ty::Slice(element)),
            Ty::Ref(_, Ty::Struct(v)) => self.vec_fields(*v).map(|(_, _, element)| Ty::Slice(intern(element))),
            _ => None,
        }
    }

    /// (start address, length, element type) of an indexed target (array / slice / a reference to one)
    pub(crate) fn indexable(&mut self, e: &Expr) -> R<(Value, Value, Ty)> {
        self.indexable_as(e, None)
    }

    /// An expected element type can choose between array results of a method with
    /// multiple implementations of the same trait.
    #[cold]
    fn indexed_method_result(&self, expr: &Expr, element: Ty) -> Option<Ty> {
        let Expr::MethodCall(receiver, name, generics, args, _) = strip_paren(expr) else { return None };
        if !generics.is_empty() || !args.is_empty() || self.prog.has_param(element) {
            return None;
        }
        let Ty::Assoc(projection) = self.strip_refs(self.gen_ty(receiver, 0)?) else { return None };
        let receiver = self.strip_refs(self.peek(receiver)?);
        let Ty::Struct(sid) = receiver else { return None };
        let method = self.prog.self_method(sid, name)?;
        let overloads = self.prog.overloads.get(&self.prog.names[method as usize])?;
        let mut results = overloads.iter().filter_map(|&id| {
            let sig = &self.prog.sigs[id as usize];
            let trait_name = sig.impl_trait.as_deref()?;
            let trait_name = trait_name.split('<').next().unwrap_or(trait_name).trim().rsplit("::").next()?;
            if !sig.has_self || sig.params.len() != 1 {
                return None;
            }
            let declared = self.projected_bound_args(projection, trait_name)?;
            let [declared] = declared.as_slice() else { return None };
            let mut inferred = vec![None; sig.generics.len()];
            if !self.prog.match_ty(sig.self_ty?, receiver, &mut inferred) {
                return None;
            }
            let result = self.prog.partial_subst(sig.ret, &inferred);
            match result {
                Ty::Array(item, _) if *item == element && result == *declared => Some(result),
                _ => None,
            }
        });
        match (results.next(), results.next()) {
            (Some(result), None) => Some(result),
            _ => None,
        }
    }

    pub(crate) fn indexable_as(&mut self, e: &Expr, expected_element: Option<Ty>) -> R<(Value, Value, Ty)> {
        self.try_indexable_as(e, expected_element)?.ok_or_else(|| "cannot index into a value of type `!`".to_owned())
    }

    /// A diverging base has already transferred control, before evaluation
    /// of either range bound. In particular an array element can break.
    fn try_indexable_as(&mut self, e: &Expr, expected_element: Option<Ty>) -> R<Option<(Value, Value, Ty)>> {
        if self.is_mut_recv(e) {
            let at = std::mem::take(&mut self.mut_recv);
            let pm = std::mem::replace(&mut self.bk.place_mut, true);
            let r = self.try_indexable_as(e, expected_element);
            self.bk.place_mut = pm;
            self.mut_recv = at;
            return r;
        }
        // (a range of a range, `v[a..][..n]` (aho-corasick's `dfa.trans[sid..][..stride]`): the inner range as the
        // slice it borrows, `&v[a..]` / `&mut v[a..]` in a place written through)
        if let Expr::Index(_, ix, _) = strip_paren(e) {
            let range = if matches!(&**ix, Expr::Range(..)) { Some(e.clone()) } else { self.range_value_index(e) };
            if let Some(index) = range {
                let r = self.keep_expr(Expr::Ref(self.bk.place_mut, Box::new(index)));
                return self.try_indexable_as(r, None);
            }
        }
        // (a place written or borrowed mutably through an Rc's / Arc's shared value, `&mut a[0]` of an `Rc<[u8]>`:
        // rustc's E0596)
        if self.bk.place_mut {
            let mut pt = self.peek(e);
            while let Some(Ty::Ref(_, i)) = pt {
                pt = Some(*i);
            }
            if let Some(Ty::Struct(sid)) = pt {
                if self.prog.is_prelude_rc(self.prog.base_of(sid)) {
                    let n = &self.prog.structs[self.prog.base_of(sid) as usize].name;
                    return err(expr_start(e), format!("cannot borrow data in an `{n}` as mutable (E0596)"));
                }
                let base = self.prog.base_of(sid);
                if self.prog.deref_to_seq.contains(&base)
                    && self.prog.struct_item.get(base as usize).is_some_and(|&item| item < self.prog.prelude_from)
                    && self.prog.std_method(sid, "deref").is_some()
                    && self.prog.std_method(sid, "deref_mut").is_none()
                {
                    return err(expr_start(e), "cannot mutably index through a type without `DerefMut` (E0596)");
                }
                if let Some(message) = self.shared_target(sid, false) {
                    return err(expr_start(e), message);
                }
            }
        }
        // (`t[i]` / `t[a..]` of a reference to an Rc or an Arc, `t: &mut Arc<Vec<T>>` (zust's lexer): through the
        // reference first, `(*t)[i]`, and then the pointer's Deref below, as rustc's autoderef does)
        if let Some(Ty::Ref(_, inner)) = self.peek(e)
            && self.prog.rc_receiver(self.strip_refs(*inner)).is_some()
        {
            let d = self.keep_expr(Expr::Unary("*".into(), Box::new(paren(e)), crate::parse::Span::default()));
            return self.try_indexable_as(d, expected_element);
        }
        let own = std::mem::take(&mut self.index_owns);
        // (`g[i]` (g: MutexGuard<Vec<T>> and so on): `(*g)[i]`)
        if let Some(d) = self.user_deref(e) {
            let d = self.keep_expr(d);
            // (a read through `deref_mut` (a RefMut's) borrows the guard shared, as `*g` does: `let g = ..; g[0]`)
            self.deref_shared(d);
            return self.try_indexable_as(d, None);
        }
        // (-O: what was read before the loop)
        if !self.hoisted.is_empty() {
            // (the key is the expression's Debug string, in place of the syn version's token string)
            let key = format!("{e:?}");
            if let Some(&(_, b, l, t, chk)) = self.hoisted.iter().rev().find(|h| h.0 == key) {
                if let Some((ok, len, i)) = chk {
                    let sp = match e {
                        Expr::Index(_, _, isp) => isp.at,
                        _ => expr_start(e),
                    };
                    self.index_check(ok, len, i, sp);
                }
                return Ok(Some((b, l, t)));
            }
        }
        // (`c[0]` of a struct whose `Deref` is to a slice / str (`type Target = [T]`): `c.deref()[0]`, `deref_mut`
        // for a `&mut c[0]`)
        let mut pt = self.peek(e);
        while let Some(Ty::Ref(_, i)) = pt {
            pt = Some(*i);
        }
        if let Some(Ty::Struct(sid)) = pt {
            if self.vec_fields(sid).is_none() {
                let m = if self.bk.place_mut && self.prog.std_method(sid, "deref_mut").is_some() { "deref_mut" } else { "deref" };
                if let Some(did) = self.deref_impl_method(sid, m) {
                    let ret = self.prog.sigs[did as usize].ret;
                    // (or to a Vec / an array: `self[..]` of bstr's `BString`, `Deref<Target = Vec<u8>>`)
                    let seq = match self.strip_refs(ret) {
                        Ty::Slice(_) | Ty::Array(..) => true,
                        Ty::Struct(v) => self.vec_fields(v).is_some(),
                        _ => false,
                    };
                    if seq && self.prog.sigs[did as usize].impl_trait.as_deref().is_some_and(|t| t == "Deref" || t == "DerefMut") {
                        let d = self.keep_expr(mcall(paren(e), m, vec![]));
                        return self.try_indexable_as(d, None);
                    }
                    if matches!(self.strip_refs(ret), Ty::Slice(_)) {
                        let d = self.keep_expr(self.deref_call(e, sid, m));
                        return self.try_indexable_as(d, None);
                    }
                    // (a generic `Deref` (`Arc<[T]>`'s `&T`): what it gives for this struct)
                    if self.prog.has_param(ret) {
                        let d = self.keep_expr(self.deref_call(e, sid, m));
                        // (or an array or a Vec, `W<[u8; 4]>` of an `impl<T> Deref for W<T> { type Target = T; }`)
                        if self.peek(d).is_some_and(|ty| match self.strip_refs(ty) {
                            Ty::Slice(_) | Ty::Array(..) => true,
                            Ty::Struct(target) => self.vec_fields(target).is_some(),
                            _ => false,
                        }) {
                            return self.try_indexable_as(d, None);
                        }
                    }
                }
            }
        }
        let is_const = matches!(e, Expr::Path(..)) && self.const_of(e).is_some();
        let from = self.bk_mark();
        let p = if is_place_expr(e) && !is_const {
            self.place(e)?
        } else {
            // (a new value an index expression indexes (`[A(1)][0]`, `f()[0]`, `Box::new([..])[0]`, `vec![..][1]`) is a
            // temporary of the statement: dropped with them. Not for the other callers (a `for` loop owns its array, or
            // moves its elements out))
            let fresh = own
                && matches!(strip_paren(e), Expr::Array(_) | Expr::Repeat(..) | Expr::Call(..) | Expr::MethodCall(..) | Expr::Macro(..) | Expr::Struct(..) | Expr::Tuple(_));
            let block = own && matches!(strip_paren(e), Expr::Block(None, ..) | Expr::If(..) | Expr::Match(..));
            let expected = expected_element.and_then(|element| match strip_paren(e) {
                // The result of [][index] supplies its otherwise unknown element type.
                Expr::Array(values) if values.is_empty() => Some(Ty::Array(intern(element), 0)),
                _ => self.indexed_method_result(e, element),
            });
            // (the parts of a new value are read, also one that is written to: `&mut [*g][..]`)
            let pm = std::mem::take(&mut self.bk.place_mut);
            let made = self.expr(e, expected);
            self.bk.place_mut = pm;
            match made? {
                (None, Ty::Never) => return Ok(None),
                (Some(a), t) if t.is_agg() => {
                    if block {
                        let a = self.own_block_value(a, t);
                        Place::Mem(a, 0, t)
                    } else {
                        if fresh {
                            self.own_temp(a, t);
                        }
                        Place::Mem(a, 0, t)
                    }
                }
                (Some(v), t @ Ty::Box(i)) => {
                    if fresh || block {
                        self.own_temp(v, t);
                    }
                    Place::Mem(v, 0, *i)
                }
                (Some(v), Ty::Ref(_, i)) => Place::Mem(v, 0, *i),
                (_, t) => {
                    return err(SP, format!("cannot index into a value of type `{}`", self.prog.tn(t)));
                }
            }
        };
        self.bk_autoderef(e, from);
        self.indexed_place(p).map(Some)
    }

    /// A block's value as a temporary of the statement. The value may be at the address of the variable it was moved
    /// from, which can be assigned again while the temporary lives (`f(&({ xs })[..], { xs = g(); 1 })`): a copy
    fn own_block_value(&mut self, v: Value, ty: Ty) -> Value {
        let v = if ty.is_agg() && self.take_fresh(v).is_none() {
            let copy = self.temp(ty);
            self.copy(copy, v, ty);
            copy
        } else {
            v
        };
        self.own_temp(v, ty);
        v
    }

    /// The elements of a place that is an array, a slice or a Vec, through references and boxes: (pointer, length,
    /// element type)
    fn indexed_place(&mut self, mut p: Place) -> R<(Value, Value, Ty)> {
        loop {
            p = match p {
                Place::Mem(a, o, Ty::Array(t, n)) => {
                    let base = self.addr_plus(a, o);
                    let len = self.b.ins().iconst(types::I64, n as i64);
                    return Ok((base, len, *t));
                }
                // (`&[T]` / `Box<[T]>` in memory, or a slice place: the (pointer, length) pair)
                Place::Mem(a, o, Ty::Ref(_, Ty::Slice(t)) | Ty::Box(Ty::Slice(t))) => {
                    let base = self.load_pointer_word(a, o);
                    let len = self.load_fat_metadata(a, o);
                    return Ok((base, len, **t));
                }
                Place::Mem(a, o, Ty::Slice(t)) => {
                    let base = self.load_pointer_word(a, o);
                    let len = self.load_fat_metadata(a, o);
                    return Ok((base, len, *t));
                }
                // Vec<T>: the (ptr, len) fields
                Place::Mem(a, o, Ty::Struct(sid)) if self.vec_fields(sid).is_some() => {
                    let (po, lo, t) = self.vec_fields(sid).unwrap();
                    let base = self.load_pointer_word(a, o + po as i32);
                    let len = self.load_pointer_word(a, o + lo as i32);
                    return Ok((base, len, t));
                }
                Place::Mem(a, o, Ty::Ref(_, i) | Ty::Box(i)) => {
                    let ptr = self.load_pointer_word(a, o);
                    Place::Mem(ptr, 0, *i)
                }
                Place::Var(v, Ty::Ref(_, i) | Ty::Box(i)) => {
                    let ptr = self.b.use_var(v);
                    Place::Mem(ptr, 0, *i)
                }
                p => {
                    return err(SP, format!("cannot index into a value of type `{}`", self.prog.tn(p.ty())));
                }
            }
        }
    }

    /// The place inside a box, including a box reached through references.
    pub(crate) fn boxed_place(e: &Expr, mut ty: Ty) -> Expr {
        let mut place = e.clone();
        while let Ty::Ref(_, inner) = ty {
            place = Expr::Unary("*".into(), Box::new(paren(&place)), Default::default());
            ty = *inner;
        }
        Expr::Unary("*".into(), Box::new(paren(&place)), Default::default())
    }

    /// `t[k]` / `t[a..]` of an Rc, an Arc or a Box (through references) of a value that is not a Vec (a String, a
    /// HashMap, a VecDeque): the place it points to, `**t`, typed, which is indexed then, as rustc's autoderef does
    /// (`&t[1..]` of a `&Arc<String>`, `t[&k]` of an `Rc<HashMap<K, V>>`). A Vec's is indexable_as's. With the
    /// place, the Rc's or the Arc's base (None for a Box), which has no DerefMut.
    pub(crate) fn pointee_place(&mut self, b: &Expr) -> Option<(&'static Expr, Option<u32>)> {
        let ty = self.peek(b)?;
        let (inner, rc) = self.pointee_of(ty)?;
        let d = self.keep_expr(Self::boxed_place(b, ty));
        self.lets.insert(d as *const Expr as usize, inner);
        Some((d, rc))
    }

    /// What pointee_place reaches through a type: the pointee and the Rc's or the Arc's base
    pub(crate) fn pointee_of(&self, ty: Ty) -> Option<(Ty, Option<u32>)> {
        let (inner, rc) = match self.strip_refs(ty) {
            Ty::Box(i) if !i.is_unsized() => (*i, None),
            t => {
                let (base, inner) = self.prog.rc_receiver(t)?;
                (inner, Some(base))
            }
        };
        match inner {
            Ty::Struct(sid) if self.vec_fields(sid).is_none() => Some((inner, rc)),
            _ => None,
        }
    }

    /// Borrow a subslice through a range expression or a pair of bounds.
    pub(crate) fn slice_range(&mut self, base: &Expr, rg: &Expr, m: bool) -> R<V> {
        // `&s[a..b]` (String / &str): cuts at byte positions, panics if not on a char boundary
        let base_ty = self.peek(base);
        let bt = base_ty.map(|t| self.strip_refs(t));
        if m && let Some(Ty::Struct(sid)) = bt
            && let Some(message) = self.shared_target(sid, true)
        {
            return err(expr_start(base), message);
        }
        if let Some(ty) = base_ty
            && let Some(Ty::Box(inner @ Ty::Struct(sid))) = bt
            && (self.unsized_deref_of(*inner, false).is_some()
                || self.vec_fields(*sid).is_none() && self.deref_target(*sid).is_some_and(|target| matches!(target, Ty::Str | Ty::Slice(_) | Ty::Array(..))))
        {
            let boxed = self.keep_expr(Self::boxed_place(base, ty));
            self.lets.insert(boxed as *const Expr as usize, *inner);
            return self.slice_range(boxed, rg, m);
        }
        // (`&t[1..]` of a `&Arc<String>` / a `&Box<String>`: the String's range)
        if let Some((d, rc)) = self.pointee_place(base) {
            // (a `&mut` range of an Rc's or an Arc's shared value: rustc's E0596)
            if let (true, Some(rc)) = (m, rc) {
                let n = &self.prog.structs[rc as usize].name;
                return err(expr_start(base), format!("cannot borrow data in an `{n}` as mutable (E0596)"));
            }
            return self.slice_range(d, rg, m);
        }
        let is_string = matches!(bt, Some(Ty::Struct(sid))
            if self.prog.structs[sid as usize].base.is_none() && self.prog.structs[sid as usize].name == "String");
        // (`&s[1..3]` of a struct whose Deref is to a String or a Vec (`impl Deref for Name { type Target = String; }`):
        // the target's range)
        if !is_string
            && let Some((d, target)) = self.deref_for_index(base, m)
            && self.range_through_deref(target, 0)
        {
            if m && !matches!(&d, Expr::Unary(_, c, _) if Self::is_deref_mut_call(c)) {
                return err(expr_start(base), format!("cannot borrow data in dereference of `{}` as mutable (E0596)", self.prog.tn(bt.unwrap())));
            }
            let d = self.keep_expr(d);
            self.lets.insert(d as *const Expr as usize, target);
            return self.slice_range(d, rg, m);
        }
        if matches!(base_ty, Some(Ty::Struct(_)))
            && let Some((method, trait_name, ret)) = self.unsized_deref_method(base, m)
            && matches!(ret, Ty::Ref(mut_ref, Ty::Str | Ty::Slice(_)) if !m || mut_ref)
            && !self.prog.has_param(ret)
        {
            let deref = self.keep_expr(mcall(paren(base), method, vec![]));
            let key = deref as *const Expr as usize;
            self.lets.insert(key, ret);
            self.explicit_traits.insert(key, trait_name.to_string());
            return self.slice_range(deref, rg, m);
        }
        // (`&s[a..b]` of a struct whose `Deref` is to `str` / a slice (`Rc<str>`, `Arc<[T]>`): `s.deref()[a..b]`)
        if let (false, Some(Ty::Struct(sid))) = (is_string, bt) {
            if self.vec_fields(sid).is_none() && self.prog.std_method(sid, "deref").is_some_and(|d| {
                let ret = self.prog.sigs[d as usize].ret;
                matches!(self.strip_refs(ret), Ty::Str | Ty::Slice(_)) || self.prog.has_param(ret)
            }) {
                // (a `&mut` range of a type with no DerefMut (an Rc / Arc's shared value): rustc's E0596)
                if m && self.prog.std_method(sid, "deref_mut").is_none() {
                    let n = &self.prog.structs[self.prog.base_of(sid) as usize].name;
                    let what = if matches!(n.as_str(), "Rc" | "Arc") { format!("data in an `{n}`") } else { format!("data in dereference of `{}`", self.prog.tn(Ty::Struct(sid))) };
                    return err(expr_start(base), format!("cannot borrow {what} as mutable (E0596)"));
                }
                let m2 = if m { "deref_mut" } else { "deref" };
                let d = self.keep_expr(mcall(paren(base), m2, vec![]));
                if self.peek(d).is_some_and(|t| matches!(self.strip_refs(t), Ty::Str | Ty::Slice(_))) {
                    return self.slice_range(d, rg, m);
                }
            }
        }
        let sref = Ty::Ref(m, intern(Ty::Str));
        // (a block whose type inference has no record of, `&({ let t = f(); t })[..]` in a copied body (a `for`'s):
        // evaluated here, once, for the type it has)
        let mut value = None;
        if base_ty.is_none() && matches!(strip_paren(base), Expr::Block(None, ..) | Expr::If(..) | Expr::Match(..)) {
            let (v, ty) = self.expr(base, None)?;
            let Some(v) = v else { return Ok((None, Ty::Never)) };
            // (a temporary of the statement; a box of a sized value is that value's address)
            let v = self.own_block_value(v, ty);
            value = Some((v, match ty {
                Ty::Box(inner @ Ty::Struct(_)) => *inner,
                ty => ty,
            }));
        }
        let evaluated_string = value.is_some_and(|(_, ty)| matches!(self.strip_refs(ty), Ty::Str)
            || matches!(self.strip_refs(ty), Ty::Struct(sid) if self.prog.structs[sid as usize].base.is_none() && self.prog.structs[sid as usize].name == "String"));
        let str_fat = if let (true, Some((v, ty))) = (evaluated_string, value) {
            // (a String is its address, as a reference to it)
            let borrowed = if matches!(ty, Ty::Ref(..)) { ty } else { Ty::Ref(m, intern(ty)) };
            Some(self.deref_coerce(Some(v), borrowed, sref))
        } else if is_string {
            let text = self.string_text(paren(base), m);
            let ne = self.keep_expr(text);
            // (inference keys are addresses: a block's locals keep their types in the copy, `&({ let t = f(); t })[..]`
            // inside the block of another such range)
            if !is_place_expr(base)
                && let Expr::MethodCall(receiver, ..) = ne
            {
                let (mut original, mut copied) = (vec![], vec![]);
                expr_type_keys(strip_paren(base), &mut original);
                expr_type_keys(strip_paren(receiver), &mut copied);
                copy_types(&mut self.lets, original, copied);
            }
            Some(self.expr(ne, Some(sref))?)
        } else if let Some(ty) = base_ty && matches!(bt, Some(Ty::Box(Ty::Str))) {
            // Dereference any outer references, then the box, before borrowing its str.
            let str_place = Self::boxed_place(base, ty);
            let borrow = self.keep_expr(Expr::Ref(m, Box::new(str_place)));
            Some(self.expr(borrow, Some(sref))?)
        } else if bt == Some(Ty::Str) {
            if base_ty == Some(Ty::Str) {
                let borrow = self.keep_expr(Expr::Ref(m, Box::new(base.clone())));
                Some(self.expr(borrow, Some(sref))?)
            } else {
                let from = self.bk_mark();
                let (value, ty) = self.expr(base, None)?;
                self.bk_autoderef(base, from);
                Some(self.deref_coerce(value, ty, sref))
            }
        } else if let Some(ty) = base_ty
            && let Some(target) = self.text_step(ty)
        {
            // (text behind several pointers, `b[1..]` of an `Rc<Box<str>>` or a `B<Cow<str>>`: one deref, and on from there)
            let place = self.keep_expr(Self::boxed_place(base, ty));
            self.lets.insert(place as *const Expr as usize, target);
            return self.slice_range(place, rg, m);
        } else {
            None
        };
        if let Some((fv, ty)) = str_fat {
            let Some(fat) = fv else { return Ok((None, Ty::Never)) };
            if m && ty != sref {
                return Err(self.at(expr_start(base), MUT_THROUGH_SHARED.to_string()));
            }
            let ptr = self.load_pointer_word(fat, 0);
            let len = self.load_fat_metadata(fat, 0);
            let Some((lo, hi)) = self.slice_index_bounds(rg, len)? else { return Ok((None, Ty::Never)) };
            let c1 = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, lo, hi);
            self.panic_unless_at(c1, 5, expr_start(rg), Some("slice index starts after it ends".into()));
            let c2 = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, hi, len);
            self.panic_unless_at(c2, 5, expr_start(rg), Some("slice end index out of range".into()));
            for idx in [lo, hi] {
                let ok = self.char_boundary(ptr, len, idx);
                self.panic_unless_at(ok, 5, expr_start(rg), Some("byte index is not a char boundary".into()));
            }
            let start = self.b.ins().iadd(ptr, lo);
            let n = self.b.ins().isub(hi, lo);
            let fat = self.make_fat_v(start, n);
            return Ok((Some(fat), sref));
        }
        let (ptr, len, elem) = match value {
            Some((v, Ty::Ref(_, i))) => self.indexed_place(Place::Mem(v, 0, *i))?,
            Some((v, Ty::Box(i))) => self.indexed_place(Place::Mem(v, 0, *i))?,
            Some((v, ty)) if ty.is_agg() => self.indexed_place(Place::Mem(v, 0, ty))?,
            Some((_, ty)) => return err(SP, format!("cannot index into a value of type `{}`", self.prog.tn(ty))),
            None => {
                // (a new value is a temporary of the statement, `&f()[..]` or `&[a(), b()][..]`: a range only borrows)
                self.index_owns = true;
                // (`w[..2].sort()` through a Deref to an array: `deref_mut`)
                let pm = std::mem::replace(&mut self.bk.place_mut, m);
                let indexed = self.try_indexable_as(base, None);
                self.bk.place_mut = pm;
                let Some(indexed) = indexed? else { return Ok((None, Ty::Never)) };
                indexed
            }
        };
        let Some((lo, hi)) = self.slice_index_bounds(rg, len)? else { return Ok((None, Ty::Never)) };
        let c1 = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, lo, hi);
        self.panic_unless_at(c1, 5, expr_start(rg), Some("slice index starts after it ends".into()));
        let c2 = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, hi, len);
        self.panic_unless_at(c2, 5, expr_start(rg), Some("slice end index out of range".into()));
        let ptr = self.vec_data(base, ptr, elem);
        let start = self.elem_addr(ptr, lo, elem);
        let n = self.b.ins().isub(hi, lo);
        let fat = self.make_fat_v(start, n);
        Ok((Some(fat), Ty::Ref(m, intern(Ty::Slice(intern(elem))))))
    }

    fn slice_index_bounds(&mut self, index: &Expr, len: Value) -> R<Option<(Value, Value)>> {
        if matches!(index, Expr::Range(..)) {
            return self.range_bounds(index, len).map(Some);
        }
        let helper = self.prog.index["__exr_slice_bound_pair"];
        let result = self.call_fn(helper, Some((len, Ty::Usize)), &[index], None, None, expr_start(index))?;
        let (Some(pair), Ty::Struct(sid)) = result else { return Ok(None) };
        let fields = &self.prog.structs[sid as usize].fields;
        let start = self.b.ins().load(types::I64, mf(), pair, fields[0].2 as i32);
        let end = self.b.ins().load(types::I64, mf(), pair, fields[1].2 as i32);
        Ok(Some((start, end)))
    }

    /// For an array literal or `vec![..]`: whether its element type is not known before its first element, which
    /// rustc coerces to a fresh type (no coercion site, a `&mut` place there is moved), the later ones to the first's
    /// type. So where nothing is expected, or only what inference found (an unannotated `let`'s initializer, an argument
    /// for a type parameter not known yet: Bk::exp_hint), or an annotation whose element is a hole (`[_; 1]`,
    /// `Vec<_>`). Some(written element) where the annotation gives it with holes inside (`Vec<Option<_>>`)
    pub(crate) fn elems_first_open(&mut self, expected: Option<Ty>, vec: bool) -> Option<Option<Ty>> {
        let let_hint = std::mem::take(&mut self.bk.exp_hint);
        let hint_ann = if let_hint { self.bk.hint_ann_next.take() } else { None };
        if !self.bk_on() {
            return None;
        }
        if expected.is_none() || let_hint && hint_ann.is_none() {
            return Some(None);
        }
        let elem_of = |a: Ty| match a {
            Ty::Array(x, _) | Ty::Slice(x) if !vec => Some(*x),
            Ty::Struct(sid) if vec => {
                let base = self.prog.base_of(sid);
                (self.prog.is_prelude_ty(Ty::Struct(base)) && crate::prelude::unrenamed(&self.prog.structs[base as usize].name) == "Vec")
                    .then(|| self.prog.structs[sid as usize].args.first().copied())
                    .flatten()
            }
            _ => None,
        };
        match hint_ann.and_then(elem_of) {
            Some(Ty::Param(crate::program::HOLE)) => Some(None),
            Some(x) if has_hole(self.prog, x) => Some(Some(x)),
            _ => None,
        }
    }

    /// Before the first element of such a literal: a place moved in, a hint for what the element is built of
    /// (`vec![Some(v)]`). Whether it is moved
    pub(crate) fn elem_first_hint(&mut self, open: Option<Option<Ty>>, e: &Expr, elem: Option<Ty>) -> bool {
        let Some(ann) = open else { return false };
        let moved = ann.is_none() && matches!(strip_paren(e), Expr::Path(..) | Expr::Field(..));
        if moved {
            self.bk.move_mut_next = true;
            self.bk.move_mut_hint = elem.is_some();
        }
        self.bk.hint_next = true;
        self.bk.hint_ann_next = ann;
        moved
    }

    pub(crate) fn tuple_lit(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::Tuple(elems) = e else { unreachable!() };
        let base = self.prog.tuple_base(elems.len());
        let args: Vec<(usize, &Expr)> = elems.iter().enumerate().collect();
        let mut sources = (self.bk.tuple_scrutinee == e as *const Expr as usize).then(Vec::new);
        let result = self.adt_value(base, None, &args, expected, SP, sources.as_mut(), None);
        if sources.is_some() {
            self.bk.scrut_fields = sources;
        }
        result
    }

    fn prioritize_prefix(&mut self, prefix: &[usize]) {
        let Some(&id) = self.prog.index.get("__exr_cleanup_prefix") else { return };
        let last = self.temps[*prefix.last().unwrap()].flag;
        let first = self.temps[prefix[0]].flag;
        let last = self.b.ins().stack_addr(PTR, last, 0);
        let first = self.b.ins().stack_addr(PTR, first, 0);
        let f = self.fref(id, &self.prog.sigs[id as usize]);
        self.b.ins().call(f, &[last, first]);
    }

    /// The completed aggregate now owns each initialized element.
    pub(crate) fn finish_prefix(&mut self, prefix: Vec<usize>) {
        for index in prefix.into_iter().rev() {
            let temp = self.temps.remove(index);
            if self.cleanup_head.is_some() { self.clear_flag(temp.flag); }
        }
    }

    fn may_leave(e: &Expr) -> bool {
        match e {
            Expr::Break(..) | Expr::Continue(..) | Expr::Return(..) | Expr::Try(..) | Expr::Macro(..) => true,
            Expr::Closure(..) => false,
            _ => {
                let mut found = false;
                crate::ast_closure::each_child_pub(e, &mut |child| found = found || Self::may_leave(child));
                found
            }
        }
    }

    pub(crate) fn array_lit(&mut self, e: &Expr, expected: Option<Ty>) -> R<V> {
        let Expr::Array(elems) = e else { unreachable!() };
        let first_open = self.elems_first_open(expected, false);
        let mut elem = match expected {
            Some(Ty::Array(t, _)) | Some(Ty::Slice(t)) => Some(*t),
            // (`v == []` / `v == [1, 2]`: the element type of the Vec it is compared with)
            Some(Ty::Struct(sid)) if self.prog.structs[self.prog.base_of(sid) as usize].name == "Vec" => {
                self.prog.structs[sid as usize].args.first().copied()
            }
            _ => None,
        };
        // (elements that are distinct closures with no captures and one signature: their fn pointer, as rustc
        // coerces them; also over the first element's closure type inference may have given)
        let is_clo = |t: Option<Ty>| matches!(t, Some(Ty::Struct(s)) if self.prog.closure_of_struct.contains_key(&self.prog.base_of(s)));
        // (also over the first element's `&String`, which inference may have given)
        let string_ref = |t: Option<Ty>| matches!(t, Some(Ty::Ref(_, Ty::Struct(s))) if self.prog.struct_index.get("String") == Some(&self.prog.base_of(*s)));
        let met = if matches!(expected, Some(Ty::Array(..) | Ty::Slice(_))) { None } else { self.met(e) };
        if expected.is_none() || self.is_plain_init(e) {
            self.elements_hinted(e)?;
        }
        if met.is_some() {
            elem = met;
        } else if elem.is_none() || string_ref(elem) || matches!(elem, Some(Ty::Ref(_, Ty::Struct(s))) if self.std_struct_name(*s) == "Vec") {
            let refs = elems.iter().collect::<Vec<_>>();
            if let Some(t) = self.str_refs_lub(&refs).or_else(|| self.borrowed_lub(&refs)) {
                elem = Some(t);
            }
        }
        if elem.is_none() || is_clo(elem) {
            if let Some(f) = self.closures_lub(&elems.iter().collect::<Vec<_>>()) {
                self.lub_fnptr += 1;
                let r = self.array_lit(e, Some(Ty::Array(crate::types::intern(f), elems.len() as u32)));
                self.lub_fnptr -= 1;
                return r;
            }
        }
        // (a Vec's element type is only a hint: if the elements differ, theirs wins (`v == ["a"]` with v: Vec<String>))
        let mut soft = met.is_none() && matches!(expected, Some(Ty::Struct(_)));
        // `[&a as &dyn Tr, &b]`: if any element is `&dyn`, all of them become that
        if !matches!(elem, Some(Ty::Ref(_, Ty::Dyn(_)))) {
            if let Some(d) = elems.iter().find_map(|e| match e {
                Expr::Cast(_, ty) => match self.parse_ty(ty) {
                    Ok(t @ Ty::Ref(_, Ty::Dyn(_))) => Some(t),
                    _ => None,
                },
                _ => None,
            }) {
                elem = Some(d);
            }
        }
        // Until the array is fully initialized, an early exit drops the
        // initialized prefix as separate temporaries in reverse order.
        let mut last_exit = None;
        let mut prefix = vec![];
        let mut layout = None;
        // (an element type the context gives: each element is coerced to it by deref, as at a coercion site
        // (`[&x]` with x: `&[u8]` where `[&[u8]; 1]` is expected))
        let given = !soft && matches!(elem, Some(Ty::Ref(..)));
        for (k, e) in elems.iter().enumerate() {
            let moved = k == 0 && self.elem_first_hint(first_open, e, elem);
            let temps = self.temps.len();
            let (v, t) = self.expr(e, elem)?;
            if t == Ty::Never {
                return Ok((None, Ty::Never));
            }
            if self.cleanup_head.is_some() && self.temps.len() > temps && !prefix.is_empty() {
                self.prioritize_prefix(&prefix);
            }
            // (a coercion site, as a struct literal's field: a place of a `&mut` is reborrowed, and the array holds the
            // loan (`[rr]` of rr: `&mut &mut i32` as a `[&mut i32; 1]`, then `**rr = 1` while it lives, E0506))
            if let (true, Some(w @ Ty::Ref(..)), false) = (given, elem, moved) {
                self.bk_reborrow_let(e, w);
            }
            let (v, t) = match elem {
                Some(et) if given && t != et && matches!(t, Ty::Ref(_, Ty::Ref(..))) => self.deref_coerce(v, t, et),
                _ => (v, t),
            };
            match elem {
                Some(et) if soft && t != et => elem = Some(t),
                Some(et) => self.same(SP, t, et)?,
                None => elem = Some(t),
            }
            soft = false;
            if k == 0 && elems.len() > 1 && self.needs_drop(t) {
                last_exit = if self.cleanup_head.is_some() { Some(elems.len() - 1) } else { elems.iter().rposition(Self::may_leave) };
            }
            if last_exit.is_some_and(|last| k < last) && let Some(value) = v {
                let index = self.temps.len();
                if self.own_temp(value, t).is_some() {
                    prefix.push(index);
                }
            }
            // The first element fixes the layout, even for a soft hint.
            // Store each element now so the backend doesn't have to keep
            // the entire array live in registers. Until the array is
            // complete the prefix temporaries still own the values.
            let (base, _, stride, element) = *layout.get_or_insert_with(|| {
                let element = elem.unwrap();
                let array = Ty::Array(intern(element), elems.len() as u32);
                (self.temp(array), array, self.prog.size_align(element).0, element)
            });
            self.write(Place::Mem(base, (k as u32 * stride) as i32, element), v);
        }
        // On success the array takes ownership. Preserve unrelated temporaries.
        self.finish_prefix(prefix);
        if let Some((base, array, _, _)) = layout {
            return Ok((Some(base), array));
        }
        // (an empty array nothing around it types: what inference gave it, from a bound that picks one impl (either's
        // `Left(io::Cursor::new([]))` read as a Read: a `[u8; 0]`))
        if elem.is_none() {
            if let Some(&Ty::Array(t, 0)) = self.lets.get(&(e as *const Expr as usize)) {
                if !has_hole(self.prog, *t) && !self.prog.has_param(*t) {
                    elem = Some(*t);
                }
            }
        }
        let Some(elem) = elem else {
            return err(SP, "type annotations needed for an empty array");
        };
        let t = Ty::Array(intern(elem), 0);
        Ok((Some(self.temp(t)), t))
    }

    /// An array's length (a literal or a const)
    pub(crate) fn array_len(&self, e: &Expr) -> R<u32> {
        if self.user_code && let Some((pos, message)) = crate::const_pointer::illegal_operation(self.prog, e) {
            return err(pos, self.item_line_err(format!("{}:{}: {message}", pos.line, pos.col + 1)));
        }
        let alias_const = if let Expr::Path(owner, path) = e {
            let parts = match (owner.as_deref(), path.segs.as_slice()) {
                (None, [alias, name]) => Some((alias, name)),
                (Some(crate::parse::Ty::Path(None, owner)), [name]) if owner.segs.len() == 1 => Some((&owner.segs[0], name)),
                _ => None,
            };
            // The alias carries the concrete arguments of the associated constant's owner.
            parts.filter(|(alias, _)| alias.args.is_empty() && self.prog.aliases.contains_key(&alias.name))
                .map(|(alias, name)| format!("{}::{}", alias.name, name.name))
        } else {
            None
        };
        match e {
            Expr::Lit(l, _) if matches!(lit::lit(l), Some(Lit::Int(_))) => {
                let Some(Lit::Int(i)) = lit::lit(l) else { unreachable!() };
                i.base10_digits().parse::<u32>().or_else(|er| err(SP, er))
            }
            Expr::Path(q, p) if let Some(constant) = self.trait_const_at(e) => {
                // (only a bound of the fn tells which constant it is, `where (): Tr<N>` of `[0; <()>::C]`)
                if self.user_code && self.prog.trait_const_of_path(q.as_deref(), p, &self.env, None).is_none() {
                    return Err(self.at(p.pos, "constant expression depends on a generic parameter".to_string()));
                }
                let (n, _) = self.prog.trait_const_int(&constant, 0).or_else(|er| err(SP, er))?;
                u32::try_from(n).map_err(|_| "array length exceeds the supported range".into())
            }
            Expr::Path(..) if let Some(n) = self.const_generic(e) => {
                u32::try_from(n).map_err(|_| "array length exceeds the supported range".into())
            }
            // (E0435: a local where a constant goes, `let n = 3; [0; n]`, at its name)
            Expr::Path(None, p) if self.user_code && self.const_of(e).is_none() && ident_of(p).is_some_and(|n| self.lookup(n).is_some()) => {
                Err(self.at(p.pos, "attempt to use a non-constant value in a constant (E0435)".to_string()))
            }
            Expr::Path(_, p) if alias_const.is_some() || ident_of(p).is_some() || self.const_of(e).is_some() => {
                let name = if let Some(alias) = alias_const {
                    alias
                } else if let Some(ci) = self.const_of(e) {
                    let ci = if matches!(p.segs.as_slice(), [owner, _] if owner.name == "Self") {
                        let owner = self.env.self_ty.or(self.self_sid.map(Ty::Struct));
                        self.prog.pick_const(ci, owner, None, None, Some(Ty::Usize))
                    } else {
                        ci
                    };
                    self.prog.consts[ci as usize].name.clone()
                } else {
                    ident_of(p).unwrap().to_string()
                };
                // (an instance of a generic impl's constant the path writes the arguments of, `<Succ<Zero>>::VALUE`
                // with `impl<N: Nat> Nat for Succ<N> { const VALUE: usize = N::VALUE + 1; }`: the expression, as
                // the constant's name alone leaves N unbound)
                let written_args = match e {
                    Expr::Path(Some(owner), _) => !matches!(&**owner, crate::parse::Ty::Path(None, q) if q.segs.iter().all(|s| s.args.is_empty())),
                    Expr::Path(None, p) => p.segs[..p.segs.len().saturating_sub(1)].iter().any(|s| !s.args.is_empty()),
                    _ => false,
                };
                // (and one of impls for several instances, `<W<(u8,)> as Len>::V` beside `impl Len for W<u8>`: the
                // instance's)
                if written_args && self.const_of(e).is_some_and(|ci| {
                    self.prog.const_generics.get(&ci).is_some_and(|d| d.init_uses_params) || self.prog.const_group.contains_key(&ci)
                }) {
                    return self.array_len_expr(e);
                }
                let ts = crate::types::TySyn::Array(Box::new(crate::types::TySyn::Prim(Ty::U8)), crate::types::ArrLen::Const(name));
                match self.prog.resolve(&ts) {
                    Ok(Ty::Array(_, n)) => Ok(n),
                    Ok(_) => unreachable!(),
                    // (a trait's default that names Self's associated types, `B::VALUE` with `const VALUE: usize =
                    // Self::MyA::VALUE;`: the expression, of B)
                    Err(er) => self.array_len_expr(e).or_else(|_| err(SP, er)),
                }
            }
            e => match crate::ast_summary::const_int(e) {
                Ok(v) if (0..=u32::MAX as i64).contains(&v) => Ok(v as u32),
                Err(_) => self.array_len_expr(e),
                _ => err(SP, "array length must be a literal or a const"),
            },
        }
    }

    /// An array length that is an expression over other consts: Program evaluates its text
    fn array_len_expr(&self, e: &Expr) -> R<u32> {
        // Evaluate loops on the original AST. Serializing the array type
        // first loses the position of the condition that used up the budget.
        if matches!(e, Expr::Loop(..)) || matches!(e, Expr::Block(_, _, b) | Expr::Const(b)
            if b.stmts.iter().any(|s| matches!(s, crate::parse::Stmt::Expr(Expr::While(..) | Expr::Loop(..), _))))
        {
            match self.prog.eval_const_placed(e, Ty::Usize) {
                Err(er) if er.ends_with("(long_running_const_eval)") => {
                    let error = if matches!(e, Expr::Loop(..)) { crate::parse::err_at_expr(e, &er) } else { er };
                    return err(SP, self.item_line_err(error));
                }
                _ => {}
            }
        }
        // (`Self::N` in an impl's fn body, zmij's `[0; if Self::COMPRESS { .. } else { .. }]`: Self by its name)
        let st = self.parse_ty(&crate::parse::Ty::Path(None, path_of("Self"))).ok().map(|t| match t {
            t if t.is_int() || t.is_float() || t == Ty::Char || t == Ty::Bool => crate::types::TySyn::Prim(t),
            t => crate::types::TySyn::Named(self.prog.tn(t)),
        });
        let ts = crate::ast_types::tysyn(&crate::parse::Ty::Array(Box::new(crate::parse::Ty::Path(None, path_of("u8"))), Box::new(e.clone())), st.as_ref())
            .or_else(|er| err(SP, self.item_line_err(er)))?;
        match self.resolve_body_ty(&ts) {
            Ok(Ty::Array(_, n)) => Ok(n),
            Ok(_) => err(SP, "array length must be a literal or a const"),
            Err(er) => err(SP, er),
        }
    }

    pub(crate) fn repeat_lit(&mut self, e: &Expr, expected: Option<Ty>, discard: bool) -> R<V> {
        let Expr::Repeat(x, len) = e else { unreachable!() };
        let operand = strip_paren(x);
        // Array elements must be Sized even when the repeat count is
        // zero or no concrete instantiation of the function is requested.
        if self.user_code && let Expr::Path(None, path) = operand
            && let [owner, item] = path.segs.as_slice()
            && let Some(bounds) = self.param_bound_traits(&owner.name)
        {
            use crate::types::TySyn;
            let mut types = bounds.iter().filter_map(|tr| self.prog.trait_const_types.get(&format!("{tr}::{}", item.name)));
            if let Some(TySyn::Str | TySyn::Dyn(_) | TySyn::Slice(_)) = types.next() && types.next().is_none() {
                return Err(self.at(path.pos, format!("the size for values of type `{}::{}` {}", owner.name, item.name, super::UNSIZED_ASSOC_LOCAL)));
            }
        }
        let constant_ty = match operand {
            Expr::Path(owner, p) if owner.is_some() || ident_of(p).is_none_or(|n| self.lookup(n).is_none()) => {
                self.const_of(operand).and_then(|id| {
                    let item = &self.prog.consts[id as usize];
                    item.stat.is_none().then_some(item.ty)
                })
            }
            _ => None,
        };
        let constant = constant_ty.is_some() || matches!(operand, Expr::Const(_));
        // (`[0; _]`: the length the expected array type has)
        let (n, expected) = if crate::ast_types::infer_array_len(len) {
            let concrete_array = |ty: &Ty| matches!(ty, Ty::Array(_, n) if *n < crate::types::CONST_LEN_BASE);
            let Some(array @ Ty::Array(_, n)) = expected.filter(concrete_array).or_else(|| self.peek(e).filter(concrete_array)) else {
                return err(SP, "cannot infer the array length (E0284)");
            };
            (n, Some(array))
        } else {
            (self.array_len(len)?, expected)
        };
        // (the element's type: of an expected array, or of a slice, as `&[0; N]` where `&[u8]` is expected, behind a
        // reference that is not promoted to static data (a length that is not a literal))
        let exp = match expected {
            Some(Ty::Array(t, _) | Ty::Slice(t)) => Some(*t).filter(|&t| !has_hole(self.prog, t)),
            _ => None,
        };
        let inline_never = n == 0
            && matches!(operand, Expr::Cast(inner, ty) if matches!(strip_paren(inner), Expr::Const(_)) && matches!(**ty, crate::parse::Ty::Never));
        if inline_never {
            // Check the inline operand without adding an execution path to it.
            let done = self.b.create_block();
            let check = self.b.create_block();
            self.b.ins().jump(done, &[]);
            self.b.switch_to_block(check);
            let temps = self.temps.len();
            let dead = self.dead_stmt;
            self.expr(x, exp)?;
            self.temps.truncate(temps);
            if self.b.live_block().is_some() {
                self.b.ins().trap(TrapCode::unwrap_user(1));
            }
            self.b.switch_to_block(done);
            self.dead_stmt = dead;
        }
        if n == 0 && (constant_ty == Some(Ty::Never) || inline_never) {
            let t = Ty::Array(intern(exp.unwrap_or(Ty::Never)), 0);
            return Ok(((!discard).then(|| self.temp(t)), t));
        }
        if self.user_code && let Some(t) = constant_ty.filter(|t| t.is_unsized()) {
            return err(expr_start(x), format!("the size for values of type `{}` cannot be known at compilation time {}", self.prog.tn(t), super::RIGID_REPEAT_BOUND));
        }
        let (v, elem) = self.expr(x, exp)?;
        if elem == Ty::Never {
            return Ok((None, Ty::Never));
        }
        // (coerced to the expected element type by deref, as array_lit's elements, and reborrowed as they are)
        if let Some(w @ Ty::Ref(..)) = exp {
            self.bk_reborrow_let(x, w);
        }
        let (v, elem) = match exp {
            Some(et @ Ty::Ref(..)) if elem != et && matches!(elem, Ty::Ref(_, Ty::Ref(..))) => self.deref_coerce(v, elem, et),
            _ => (v, elem),
        };
        // (E0277: two or more copies of a value need it to be Copy; a constant (`[C; 4]`, `[const { .. }; 4]`) is
        // evaluated for each)
        // (Copy as a trait: `&mut T` is not, though the borrow check's is_copy counts it, as it is reborrowed)
        let is_copy = |p: &Program, t: Ty| super::borrowck::is_copy(p, t, 0) && !copy_mut_ref(p, t, 0);
        if n >= 2 && self.user_code && !constant && !is_copy(self.prog, elem) {
            // (the type that is not Copy: an argument of a Copy type, as rustc names it (`Option<Bar>`: `Bar`,
            // `Option<&mut i32>`: `&mut i32`))
            let mut culprit = elem;
            while let Ty::Struct(sid) = culprit {
                let p = self.prog;
                let derived_copy = p.impls.contains(&(p.base_of(sid), "Copy".to_string()));
                match p.structs[sid as usize].args.iter().find(|&&a| !is_copy(p, a)) {
                    Some(&a) if derived_copy => culprit = a,
                    _ => break,
                }
            }
            return err(expr_start(x), format!("the trait bound `{}: Copy` is not satisfied (E0277)", self.prog.tn(culprit)));
        }
        if n >= 2 && self.user_code && !constant {
            self.rg_repeat_copy(x);
        }
        let t = Ty::Array(intern(elem), n);
        // A zero-length repeat still consumes the operand once. No element
        // takes ownership, so its destructor runs before the next expression.
        // Constants are instantiated per element, hence never for length zero.
        if n == 0 && !constant && let Some(value) = v && self.needs_drop(elem) {
            let start = self.temps.len();
            self.own_temp(value, elem);
            self.drop_temps(start);
        }
        // The operand has been evaluated and type checked. A discarded repeat with no drop glue needs no storage.
        if discard && !self.needs_drop(elem) {
            return Ok((None, t));
        }
        let base = self.temp(t);
        let (size, _) = self.prog.size_align(elem);
        if size == 0 {
            return Ok((Some(base), t));
        }
        let bytes = u64::from(size) * u64::from(n);
        // (an array of a constant integer (`[0u8; 24]`): written 8 bytes at a time, the values side by side)
        // (small arrays per element: accessed at the element width, so the slot's elements can become variables (SROA))
        // (large ones (over 256 bytes) loop: `[0u8; 4_000_000_000]` does not become a sequence of writes)
        if let (Some(c), true) = (v.and_then(|v| self.iconst_of(v)), elem.is_int() && size <= 4 && n > 16 && bytes <= 256) {
            let mask = if size == 8 { u64::MAX } else { (1u64 << (size * 8)) - 1 };
            let mut pat = 0u64;
            for k in 0..(8 / size) {
                pat |= ((c as u64) & mask) << (k * size * 8);
            }
            let total = bytes as u32;
            let mut fl = MemFlagsData::new();
            fl.set_notrap();
            let mut off = 0;
            for (w, ty) in [(8u32, types::I64), (4, types::I32), (2, types::I16), (1, types::I8)] {
                while off + w <= total {
                    let pv = self.b.ins().iconst(ty, (pat & if w == 8 { u64::MAX } else { (1u64 << (w * 8)) - 1 }) as i64);
                    self.b.ins().store(fl, pv, base, off as i32);
                    off += w;
                }
            }
            return Ok((Some(base), t));
        }
        if n <= 16 {
            for i in 0..n {
                self.write(Place::Mem(base, (i * size) as i32, elem), v);
            }
        } else {
            // A large array is filled by a loop
            let i = self.b.declare_var(types::I64);
            let z = self.b.ins().iconst(types::I64, 0);
            self.b.def_var(i, z);
            let head = self.b.create_block();
            let body = self.b.create_block();
            let exit = self.b.create_block();
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(head);
            let iv = self.b.use_var(i);
            let c = self.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, iv, n as i64);
            self.b.ins().brif(c, body, &[], exit, &[]);
            self.b.switch_to_block(body);
            let addr = self.elem_addr(base, iv, elem);
            self.write(Place::Mem(addr, 0, elem), v);
            let nx = self.b.ins().iadd_imm_s(iv, 1);
            self.b.def_var(i, nx);
            self.b.ins().jump(head, &[]);
            self.b.switch_to_block(exit);
        }
        Ok((Some(base), t))
    }
}

/// (an instance whose Copy needs its arguments' (`Option<&mut T>`, a derive of the program's), not
/// `PhantomData<&mut T>`)
fn copy_needs_args(p: &Program, sid: u32) -> bool {
    let b = p.base_of(sid);
    let own = p.struct_item.get(b as usize).is_some_and(|&ii| ii < p.prelude_from);
    p.impls.contains(&(b, "Copy".to_string())) && if own { p.derived.get(&b).is_some_and(|d| d.iter().any(|x| x == "Copy")) } else { p.clone_needs_args(b, false) }
}
/// t holds a `&mut` that makes it not Copy as a trait (borrowck's is_copy counts `&mut T`, which is reborrowed):
/// `&mut T`, an array or tuple of one, an instance whose Copy needs its arguments' (`Option<&mut T>`)
pub(crate) fn copy_mut_ref(p: &Program, t: Ty, depth: u32) -> bool {
    match t {
        Ty::Ref(true, _) => true,
        Ty::Array(e, _) => depth < 16 && copy_mut_ref(p, *e, depth + 1),
        Ty::Struct(sid) if p.is_tuple(sid) => depth < 16 && p.structs[sid as usize].fields.iter().any(|f| copy_mut_ref(p, f.1, depth + 1)),
        Ty::Struct(sid) => depth < 16 && copy_needs_args(p, sid) && p.structs[sid as usize].args.iter().any(|&a| copy_mut_ref(p, a, depth + 1)),
        _ => false,
    }
}

/// t names the type parameter k (`Ty::Param(k)`), in it anywhere
fn names_param(p: &Program, t: Ty, k: u32, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match t {
        Ty::Param(i) => u32::from(i) == k,
        Ty::Ref(_, i) | Ty::Ptr(_, i) | Ty::Box(i) | Ty::Array(i, _) | Ty::Slice(i) => names_param(p, *i, k, depth + 1),
        Ty::Struct(s) => p.structs[s as usize].args.iter().any(|&a| names_param(p, a, k, depth + 1)),
        Ty::Fn(f) => f.params.iter().chain([&f.ret]).any(|&a| names_param(p, a, k, depth + 1)),
        _ => false,
    }
}

fn inferred_object_field_lifetime(prog: &Program, inst: u32, value: Ty, field: Ty) -> bool {
    let Ty::Ref(_, Ty::Dyn(target)) = field else { return false };
    let Some(regions) = prog.adt_regions.get(&prog.base_of(inst)) else { return false };
    let Some((_, args)) = super::dyn_type_arguments(crate::types::dyn_autos(target).0) else { return false };
    matches!(args.as_slice(), [arg] if regions.lts.iter().any(|name| name == arg))
        && super::elided_dyn_lifetimes_fit(prog, value, field)
}
