// An associated const of a generic impl whose type is a projection that names the impl's parameters
// (enumset's `const INIT: Self::Init`, konst's `const NEW: Self` in `impl<T: Tr> S<T, T::Kind>`).
use std::marker::PhantomData;

trait Helper {
    type Init;
    const INIT: Self::Init;
}
#[derive(Debug)]
struct InitHelper(u8);
struct Set<T>(PhantomData<T>);
impl<T> Helper for Set<T> {
    type Init = InitHelper;
    const INIT: Self::Init = InitHelper(7);
}

trait IntoIterKind {
    type Kind;
}
struct IsIntoIterKind<T, K>(PhantomData<(T, K)>);
impl<T> IsIntoIterKind<T, T::Kind>
where
    T: IntoIterKind,
{
    pub const NEW: Self = Self(PhantomData);
    fn name(&self) -> &'static str {
        "kind"
    }
}
struct Slice;
impl IntoIterKind for Vec<u8> {
    type Kind = Slice;
}

fn main() {
    let a = <Set<u8> as Helper>::INIT;
    let b = <Set<String> as Helper>::INIT;
    println!("{a:?} {b:?}");
    let k = IsIntoIterKind::<Vec<u8>, Slice>::NEW;
    println!("{}", k.name());
}
