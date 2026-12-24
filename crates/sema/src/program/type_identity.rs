//! Runtime type identity is shared by constant evaluation and generated code.
//! Unlike an incremental compilation key it must not depend on which crate
//! instantiated the type or on the layout dependencies visible there.

use super::{KeyHasher, Program, Ty};
use crate::parse::{TokKind, tokenize};

impl Program {
    pub fn type_id_bits(&self, t: Ty, method: &str) -> u64 {
        let mut h = KeyHasher::new();
        self.hash_identity(t, &mut h);
        // Resolved fn pointers have already erased their regions. Preserve
        // non-elidable relationships in the written type argument.
        if method.contains("fn") && method.contains('\'') {
            let regions = fn_regions(method);
            if !regions.is_empty() {
                h.add(&regions);
            }
        }
        let mut bits = 0xcbf2_9ce4_8422_2325_u64;
        for byte in format!("{:032x}", h.finish()).bytes() {
            bits = (bits ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        bits
    }

    fn hash_identity(&self, t: Ty, h: &mut KeyHasher) {
        match t {
            Ty::Struct(sid) => {
                // The base name is qualified by module and crate during
                // flattening. In particular, aliases resolve to this same ID.
                let base = &self.structs[self.base_of(sid) as usize];
                let args = &self.structs[sid as usize].args;
                h.add(&(101u8, &base.name, args.len()));
                for &arg in args {
                    self.hash_identity(arg, h);
                }
            }
            Ty::Fn(f) => {
                if f.static_adt_output { h.add(&113u8); }
                h.add(&(109u8, f.is_unsafe, f.foreign_abi, f.params.len()));
                for &p in f.params.iter().chain([&f.ret]) {
                    self.hash_identity(p, h);
                }
            }
            Ty::Dyn(_) => h.add(&(108u8, self.tn(t))),
            Ty::Ref(m, p) | Ty::Ptr(m, p) => {
                h.add(&(if matches!(t, Ty::Ref(..)) { 100u8 } else { 104u8 }, m));
                self.hash_identity(*p, h);
            }
            Ty::Box(p) | Ty::Slice(p) | Ty::Array(p, _) => {
                match t {
                    Ty::Array(_, n) => h.add(&(105u8, n)),
                    Ty::Slice(_) => h.add(&106u8),
                    _ => h.add(&110u8),
                }
                self.hash_identity(*p, h);
            }
            _ => self.hash_ty(t, h),
        }
    }
}

/// Number lifetimes in order of first use, not declaration order. An
/// elided input has its own slot. An elided output reuses the only input.
/// Keep just the exceptions to those defaults, including references to
/// outer binders, so spelling out elidable lifetimes preserves identity.
fn fn_regions(method: &str) -> Vec<(usize, usize, usize)> {
    struct Binder<'a> {
        depth: usize,
        declared: Vec<&'a str>,
        slots: Vec<&'a str>,
        output: bool,
    }
    let mut regions = vec![];
    let Ok(tokens) = tokenize(method) else { return regions };
    let mut stack: Vec<Binder<'_>> = vec![];
    let mut depth = 0usize;
    let mut occurrence = 0;
    let mut declared = vec![];
    let mut i = 0;
    while i < tokens.len() {
        let token = &tokens[i];
        let word = token.text.as_str();
        let next = tokens.get(i + 1);
        i += 1;
        match word {
            "for" if next.is_some_and(|t| t.text == "<") => {
                declared.clear();
                while let Some(t) = tokens.get(i) {
                    i += 1;
                    if t.text == ">" { break; }
                    if t.kind == TokKind::Lifetime { declared.push(t.text.as_str()); }
                }
            }
            "fn" | "Fn" | "FnMut" | "FnOnce" if next.is_some_and(|t| t.text == "(") => {
                stack.push(Binder { depth, declared: std::mem::take(&mut declared), slots: vec![], output: false });
            }
            "<" | "(" | "[" => depth += 1,
            "-" if next.is_some_and(|t| t.text == ">") => {
                i += 1;
                if let Some(b) = stack.last_mut().filter(|b| b.depth == depth) { b.output = true; }
            }
            ">" | ")" | "]" | "," => {
                while stack.last().is_some_and(|b| b.depth >= depth) { stack.pop(); }
                if word != "," { depth = depth.saturating_sub(1); }
            }
            _ if !stack.is_empty() && (token.kind == TokKind::Lifetime || word == "&") => {
                let name = if word != "&" { word } else if let Some(t) = next.filter(|t| t.kind == TokKind::Lifetime) {
                    i += 1;
                    t.text.as_str()
                } else { "" };
                let current = stack.len() - 1;
                let output = stack[current].output;
                let implicit = name.is_empty() || name == "'_";
                if name == "'static" {
                    regions.push((occurrence, usize::MAX, 0));
                } else if !(implicit && output) {
                    let owner = stack.iter().rposition(|b| b.declared.contains(&name)).unwrap_or(current);
                    let slots = &mut stack[owner].slots;
                    let slot = slots.iter().position(|&s| !implicit && s == name).unwrap_or(slots.len());
                    let elidable = if output { slot == 0 && slots.len() == 1 } else { slot == slots.len() };
                    if owner != current || !elidable {
                        regions.push((occurrence, current - owner, slot));
                    }
                    if slot == slots.len() { slots.push(name); }
                }
                occurrence += 1;
            }
            _ => {}
        }
    }
    regions
}

#[cfg(test)]
mod tests {
    use super::fn_regions;

    #[test]
    fn binder_identity_depends_on_uses_and_scope() {
        let key = |t: &str| fn_regions(&format!("of::<{t}>"));
        assert_eq!(key("fn(&i32) -> &i32"), key("for<'a> fn(&'a i32) -> &'a i32"));
        assert_eq!(key("for<'a, 'b> fn(&'a i32, &'b i32)"), key("for<'a, 'b> fn(&'b i32, &'a i32)"));
        assert_ne!(key("fn(&i32)"), key("fn(&'static i32)"));
        assert_ne!(key("for<'a> fn(&'a i32, &'a i32)"), key("fn(&i32, &i32)"));
        assert_ne!(key("for<'a> fn(fn(&'a i32))"), key("fn(for<'a> fn(&'a i32))"));
        assert_ne!(key("for<'a, 'b> fn(&'a i32, &'b i32) -> &'b i32"), key("for<'a, 'b> fn(&'a i32, &'b i32) -> &'a i32"));
    }
}
