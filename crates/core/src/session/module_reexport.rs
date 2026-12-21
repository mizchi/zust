//! E0365 of a re-export that names a module by `self` or `super` (`pub use self as this;`, `pub use super as parent;`,
//! `pub use super::{self as p};`, `pub use self::inner::{self as t};`), wider than the module's own declaration: rustc's
//! "`self` is only public within the crate, and cannot be re-exported outside" when the module is seen in the whole
//! crate (a private module of the crate root, or `pub(crate)`), "`self` is private, and cannot be re-exported" when it is
//! seen in less. The crate root, `crate`, may be re-exported anywhere

use super::{APath, Ambiguity, PVis};

impl Ambiguity<'_, '_> {
    /// The error of the import leaf `segs` in module m, of visibility `vis`, whose keyword at token `kw` names the
    /// module (its last `super` / `crate`, or a `self` that ends it, of the module `segs` names)
    pub(super) fn module_reexport(&mut self, m: usize, segs: &[usize], root: bool, vis: &PVis, kw: usize) -> Option<(usize, String)> {
        let keyword = |x: &[u8]| matches!(x, b"self" | b"super" | b"crate");
        let target = if segs.iter().all(|&x| keyword(self.t(x))) {
            let mut cur = if segs.first().is_some_and(|&x| self.t(x) == b"crate") { 0 } else { m };
            for (i, &x) in segs.iter().enumerate() {
                match self.t(x) {
                    b"super" => {
                        cur = self.parent(cur);
                        if cur == usize::MAX {
                            return None;
                        }
                    }
                    b"self" | b"crate" if i > 0 => return None,
                    _ => {}
                }
            }
            cur
        } else {
            // (`self::inner::{self}`: the module the path names)
            let APath::Defs(d) = self.path(m, segs, root, 1) else { return None };
            let types: Vec<_> = d.iter().filter(|x| x.0 & 1 != 0 && x.1.v == u32::MAX).map(|x| x.1).collect();
            let &[x] = &types[..] else { return None };
            let it = &self.items[x.m as usize][x.i as usize];
            if it.child == usize::MAX {
                return None;
            }
            it.child
        };
        if target == 0 {
            return None;
        }
        let owner = self.parent(target);
        let decl = self.items.get(owner)?.iter().find(|it| it.child == target)?;
        let seen = self.seen_within(&decl.vis, owner)?;
        let imp = self.seen_within(vis, m)?;
        let wide_enough = match (seen, imp) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(b), Some(a)) => self.within(a, b),
        };
        if wide_enough {
            return None;
        }
        let n = String::from_utf8_lossy(self.t(kw));
        // (at the leaf's own use tree, as rustc: the `self` of `pub use self::super as p;`)
        let mut at = kw;
        while self.t(at.wrapping_sub(1)) == b":" && self.t(at.wrapping_sub(2)) == b":" && self.is_id(at.wrapping_sub(3)) {
            at -= 3;
        }
        Some((at, if seen == Some(0) {
            format!("`{n}` is only public within the crate, and cannot be re-exported outside (E0365)")
        } else {
            format!("`{n}` is private, and cannot be re-exported (E0365)")
        }))
    }

    /// The modules an item of visibility `v` declared in module `at` is seen within: None for everywhere, the crate
    /// root for the crate
    fn seen_within(&self, v: &PVis, at: usize) -> Option<Option<usize>> {
        Some(match v {
            PVis::Pub => None,
            PVis::Crate => Some(0),
            PVis::Priv => Some(at),
            PVis::Super => Some(if at == 0 { 0 } else { self.parent(at) }),
            PVis::In(p) => Some(self.module_at(p, if self.injected { 0 } else { at })?),
        })
    }
}
