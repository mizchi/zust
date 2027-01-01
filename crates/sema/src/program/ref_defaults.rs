//! Which type is Self in a call of a trait's default method where a reference implements the trait.

use super::Program;
use crate::traits::Ans;
use crate::types::{intern, Ty};

impl Program {
    /// The default method `name` that `receiver.name()` calls and its Self, where a trait of the program's that has an
    /// impl for a reference (`impl Src<u8> for &'static str`) gives it and no other fn of the program has the name: rustc's
    /// probe takes the first of the receiver and what it dereferences to at which the method takes the value, its `&` or
    /// its `&mut`. With `impl Src<u16> for str` beside that one, `"a".all()` is str's for `fn all(&self)`, and the
    /// reference's for `fn all(self)`. None where an impl has a method of the name itself, or the prelude may give the
    /// receiver one
    #[cold]
    #[inline(never)]
    pub(crate) fn ref_default_self(&self, receiver: Ty, name: &str) -> Option<(u32, Ty)> {
        let [(_, tr), rest @ ..] = self.ref_impl_defaults(name) else { return None };
        let (ours, preludes): (Vec<u32>, Vec<u32>) = self.fns_named(name)?.iter().partition(|&&id| self.is_user_fn(id));
        let [id] = *ours else { return None };
        if rest.iter().any(|(_, other)| other != tr) || self.sigs[id as usize].trait_of.as_ref() != Some(tr)
            || self.fns_named(&format!("__ref_{name}")).is_some() || self.ref_trait_hidden(tr) || self.body_method_hidden(id)
        {
            return None;
        }
        // (and `self: Box<Self>` a Box of it; no other pointer to Self is looked for)
        let takes = *self.sigs[id as usize].params.first()?;
        if !matches!(takes, Ty::Param(0) | Ty::Ref(_, Ty::Param(0)) | Ty::Box(Ty::Param(0))) {
            return None;
        }
        let mut at = receiver;
        for _ in 0..8 {
            let referent = if let Ty::Ref(_, inner) = at { *inner } else { at };
            if self.builtin_method(referent, name).is_some() || matches!(referent, Ty::Struct(s) if self.method(s, name).is_some())
                || preludes.iter().any(|&id| {
                    let sig = &self.sigs[id as usize];
                    sig.trait_of.as_ref().or(sig.impl_trait.as_ref()).is_some_and(|tr| self.tdb.holds(self, referent, tr) != Ans::No)
                })
            {
                return None;
            }
            for given in [at, Ty::Ref(false, intern(at)), Ty::Ref(true, intern(at))] {
                let own = match (takes, given) {
                    (Ty::Param(_), _) => given,
                    (Ty::Box(_), Ty::Box(inner)) => *inner,
                    (Ty::Ref(change, _), Ty::Ref(mutable, inner)) if change == mutable => *inner,
                    _ => continue,
                };
                match self.tdb.holds(self, own, tr) {
                    Ans::Yes => return Some((id, own)),
                    Ans::No => {}
                    Ans::Overflow => return None,
                }
            }
            at = match (self.probe_step(at), at) {
                (Some(next), _) => next,
                (None, Ty::Array(element, _)) => Ty::Slice(element),
                _ => return None,
            };
        }
        None
    }
}
