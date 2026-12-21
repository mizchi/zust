trait Helper {
    type Init;
    const INIT: Self::Init;
    const SECOND: Self::Init;
}
struct InitHelper;
struct Set<T>(T);
impl<T> Helper for Set<T> {
    type Init = InitHelper;
    const INIT: <Self as Helper>::Init = InitHelper;
    const SECOND: Self::Init = Self::INIT;
}
use std::marker::PhantomData;
trait IntoIterKind {
    type Kind;
}
struct IsStdKind;
impl IntoIterKind for u8 {
    type Kind = IsStdKind;
}
pub struct IsIntoIterKind<T, K>(PhantomData<(fn() -> PhantomData<T>, fn() -> K)>);
impl<T> IsIntoIterKind<T, T::Kind>
where
    T: IntoIterKind,
{
    pub const NEW: Self = Self(PhantomData);
}
fn main() {
    let _ = <Set<u8> as Helper>::SECOND;
    let _ = IsIntoIterKind::<u8, IsStdKind>::NEW;
    println!("ok");
}
