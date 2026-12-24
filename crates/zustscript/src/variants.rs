//! Variants with named fields, and how an enum's values look in JS.
//!
//! `Shape::Circle { r: 1.0 }` and the pattern `Circle { r, .. }` name a variant's fields. Before the check they become
//! the positional forms the passes after it know (`Shape::Circle(1.0)`, `Circle(r)`), in the order of the
//! declaration. The names are those of the enum's declaration, or of the TS union it was read from.

use crate::ast::{EK, Expr, Id, Item, Names, Pat, Pos, Stmt, TsEnum, each_expr_mut};
use std::collections::{HashMap, HashSet};

/// How a declared enum's values look in JS, when it says so: named fields, `@tag(kind)`, or `Circle = "circle"`
#[derive(Clone, Debug)]
pub struct Shape {
    pub js: TsEnum,
    /// the variants declared with named fields: their fields have no positions to write
    pub named: Vec<bool>,
}

struct Variant {
    of: String,
    fields: Option<Vec<String>>,
    /// declared with names here: `Circle(1.0)` is an error
    only_named: bool,
}

struct Pass<'a> {
    variants: HashMap<String, Variant>,
    records: HashSet<String>,
    /// the names a bare `Circle(..)` may be a call of instead
    values: HashSet<String>,
    names: &'a mut Names,
    next: Id,
    errors: Vec<(Pos, String)>,
}

/// Rewrites the named forms in `items`. A name it does not know is left to the checker
pub fn positional(items: &mut [Item], names: &mut Names) -> Vec<(Pos, String)> {
    let mut p = Pass { variants: HashMap::new(), records: HashSet::new(), values: HashSet::new(), names, next: 0, errors: vec![] };
    for it in items.iter_mut() {
        match it {
            Item::Record { name, .. } => {
                p.records.insert(name.clone());
            }
            Item::Enum { name, variants, from, shape, .. } => {
                let ts = from.as_ref().and_then(|f| f.repr.as_ref());
                let js = ts.or(shape.as_ref().map(|s| &s.js));
                for (k, (v, tys, _)) in variants.iter().enumerate() {
                    let only_named = shape.as_ref().is_some_and(|s| s.named[k]);
                    let fields = js.filter(|_| only_named || ts.is_some() && !tys.is_empty()).map(|j| j.fields[k].clone());
                    p.variants.entry(v.clone()).or_insert(Variant { of: name.clone(), fields, only_named });
                }
            }
            Item::Fn { name, body, .. } => {
                p.values.insert(name.clone());
                each_expr_mut(body, &mut |e| p.next = p.next.max(e.id + 1));
            }
            Item::Extern { name, .. } | Item::WasmFn { name, .. } | Item::NativeFn { name, .. } => {
                p.values.insert(name.clone());
            }
            _ => {}
        }
    }
    for it in items.iter_mut() {
        if let Item::Fn { body, .. } = it {
            each_expr_mut(body, &mut |e| p.expr(e));
        }
    }
    p.errors
}

/// `Shape::Circle` as the parser joins it in a [`EK::Record`] or a [`Pat::Record`]
fn split(n: &str) -> (Option<String>, String) {
    n.split_once("::").map_or((None, n.to_string()), |(e, v)| (Some(e.to_string()), v.to_string()))
}

/// Its value is the same wherever it is evaluated
fn pure(e: &Expr) -> bool {
    match &e.kind {
        EK::Lit(_) | EK::Var(_) | EK::Path(..) | EK::Closure(..) => true,
        EK::Field(x, _) | EK::Un(_, x) => pure(x),
        EK::Array(xs) | EK::Tuple(xs) => xs.iter().all(pure),
        _ => false,
    }
}

impl Pass<'_> {
    fn err(&mut self, pos: Pos, m: String) {
        self.errors.push((pos, m));
    }

    /// Is `n` (`Circle`, `Shape::Circle`) a variant here, not a record
    fn variant(&self, n: &str) -> bool {
        n.contains("::") || !self.records.contains(n) && self.variants.contains_key(n)
    }

    /// An expression of any type, where an error is told already
    fn hole(&mut self, pos: Pos) -> EK {
        let id = self.next;
        self.next += 1;
        EK::Loop(Box::new(Expr { id, pos, kind: EK::Block(vec![], None) }))
    }

    /// The fields of variant `v` by name, and where each of `given` is among them
    fn places(&mut self, pos: Pos, v: &str, given: &[(String, Pos)]) -> Option<(Vec<String>, Vec<usize>)> {
        let Some(fields) = self.variants[v].fields.clone() else {
            self.err(pos, format!("the fields of `{v}` have no names: write them by position (`{v}(..)`, or `{v}` when it has none)"));
            return None;
        };
        let mut at = vec![];
        for (k, (f, p)) in given.iter().enumerate() {
            match fields.iter().position(|x| x == f) {
                _ if given[..k].iter().any(|g| g.0 == *f) => self.err(*p, format!("the field `{f}` is named twice")),
                Some(i) => at.push(i),
                None => self.err(*p, format!("`{v}` has no field `{f}` (it has {})", fields.iter().map(|f| format!("`{f}`")).collect::<Vec<_>>().join(", "))),
            }
        }
        (at.len() == given.len()).then_some((fields, at))
    }

    fn expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            EK::Match(_, arms) => arms.iter_mut().for_each(|a| self.pat(&mut a.pat)),
            EK::Block(stmts, _) => {
                for s in stmts {
                    if let Stmt::Let(p, ..) = s {
                        self.pat(p);
                    }
                }
            }
            EK::Call(f, args) if !args.is_empty() => {
                let (v, bare) = match &f.kind {
                    EK::Var(n) => (n, true),
                    EK::Path(_, n) => (n, false),
                    _ => return,
                };
                if let Some(x) = self.variants.get(v)
                    && x.only_named
                    && !(bare && self.values.contains(v))
                {
                    let m = format!("`{v}` has named fields: write `{v} {{ {} }}`", x.fields.iter().flatten().map(|f| format!("{f}: ..")).collect::<Vec<_>>().join(", "));
                    self.err(f.pos, m);
                }
            }
            EK::Record(n, ..) if self.variant(n) => self.literal(e),
            _ => {}
        }
    }

    fn literal(&mut self, e: &mut Expr) {
        let EK::Record(n, given, base) = std::mem::replace(&mut e.kind, EK::Break) else { unreachable!() };
        let (en, v) = split(&n);
        let mut at = self.names.expr.remove(&e.id).unwrap_or_default();
        let vpos = en.is_some().then(|| at.remove(0));
        let id = self.next;
        self.next += 1;
        // (a function of the variant's name does not take a literal's place)
        let callee = match (en, self.variants.get(&v)) {
            (Some(en), _) => EK::Path(en, v.clone()),
            (None, Some(x)) if self.values.contains(&v) => EK::Path(x.of.clone(), v.clone()),
            _ => EK::Var(v.clone()),
        };
        if let Some(p) = vpos {
            self.names.expr.insert(id, vec![p]);
        }
        let callee = Expr { id, pos: e.pos, kind: callee };
        if !self.variants.contains_key(&v) {
            // (the checker says the variant is unknown)
            *e = callee;
            return;
        }
        if let Some(b) = &base {
            self.err(b.pos, format!("`{v} {{ ...x }}`: a variant is written with all its fields (`...` is for records)"));
        }
        let given_at: Vec<(String, Pos)> = given.iter().enumerate().map(|(k, (f, x))| (f.clone(), at.get(k).copied().unwrap_or(x.pos))).collect();
        let Some((fields, places)) = self.places(e.pos, &v, &given_at) else {
            e.kind = self.hole(e.pos);
            return;
        };
        let missing: Vec<String> = (0..fields.len()).filter(|k| !places.contains(k)).map(|k| format!("`{}`", fields[k])).collect();
        if !missing.is_empty() && base.is_none() {
            self.err(e.pos, format!("missing field(s) {} of `{v}`", missing.join(", ")));
        }
        if !missing.is_empty() {
            e.kind = self.hole(e.pos);
            return;
        }
        // (evaluated as written: when the order differs and it can be seen, each value is named first)
        let hoist = !places.is_sorted() && given.iter().filter(|g| !pure(&g.1)).count() > 1;
        let mut stmts = vec![];
        let mut args: Vec<Option<Expr>> = vec![None; fields.len()];
        for ((_, x), i) in given.into_iter().zip(places) {
            args[i] = Some(if hoist {
                let (id, pos, name) = (self.next, x.pos, format!("$f{i}"));
                self.next += 1;
                stmts.push(Stmt::Let(Pat::Bind(name.clone(), pos), None, x));
                Expr { id, pos, kind: EK::Var(name) }
            } else {
                x
            });
        }
        let call = EK::Call(Box::new(callee), args.into_iter().flatten().collect());
        e.kind = if hoist {
            let id = self.next;
            self.next += 1;
            EK::Block(stmts, Some(Box::new(Expr { id, pos: e.pos, kind: call })))
        } else {
            call
        };
    }

    fn pat(&mut self, p: &mut Pat) {
        match p {
            Pat::Wild | Pat::Bind(..) | Pat::Lit(..) => {}
            Pat::Tuple(ps) | Pat::Or(ps) => ps.iter_mut().for_each(|p| self.pat(p)),
            Pat::Variant(_, v, subs, pos) => {
                subs.iter_mut().for_each(|p| self.pat(p));
                if let Some(x) = self.variants.get(v)
                    && x.only_named
                {
                    let m = format!("`{v}` has named fields: write the pattern `{v} {{ {} }}`, or `{v} {{ .. }}`", x.fields.iter().flatten().cloned().collect::<Vec<_>>().join(", "));
                    let n = x.fields.as_ref().map_or(0, |f| f.len());
                    self.err(*pos, m);
                    if subs.len() != n {
                        *p = Pat::Wild;
                    }
                }
            }
            Pat::Record(n, fs, rest, pos) => {
                fs.iter_mut().for_each(|f| self.pat(&mut f.1));
                if !self.variant(n) {
                    return;
                }
                let (en, v) = split(n);
                if !self.variants.contains_key(&v) {
                    *p = Pat::Variant(en, v, vec![], *pos);
                    return;
                }
                let at = self.names.pat.get(pos).cloned().unwrap_or_default();
                let skip = en.is_some() as usize;
                let given: Vec<(String, Pos)> = fs.iter().enumerate().map(|(k, f)| (f.0.clone(), at.get(k + skip).copied().unwrap_or(*pos))).collect();
                let Some((fields, places)) = self.places(*pos, &v, &given) else {
                    *p = Pat::Wild;
                    return;
                };
                let mut subs = vec![Pat::Wild; fields.len()];
                for ((_, x), i) in std::mem::take(fs).into_iter().zip(&places) {
                    subs[*i] = x;
                }
                let missing: Vec<&str> = (0..fields.len()).filter(|k| !places.contains(k)).map(|k| fields[k].as_str()).collect();
                if !*rest && !missing.is_empty() {
                    let m = format!("the pattern leaves out the field(s) {} of `{v}`: name them, or end with `..`", missing.join(", "));
                    self.err(*pos, m);
                }
                *p = Pat::Variant(en, v, subs, *pos);
            }
        }
    }
}
