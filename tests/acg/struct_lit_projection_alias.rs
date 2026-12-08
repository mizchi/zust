// A struct literal through an alias to a projection (ref-cast's `#[ref_cast_custom]` expansion, used by
// schemars): `CurrentCrate::<&Value, &Self> {}` with `type CurrentCrate<From, To> = <To as RefCastOkay<From>>::CurrentCrate`
mod private {
    pub unsafe trait RefCastCustom<From: ?Sized> { type CurrentCrate; }
    pub unsafe trait RefCastOkay<From> { type CurrentCrate; type Target: ?Sized; }
    unsafe impl<'a, From: ?Sized, To: ?Sized + RefCastCustom<From>> RefCastOkay<&'a From> for &'a To {
        type CurrentCrate = To::CurrentCrate;
        type Target = To;
    }
    unsafe impl<'a, From: ?Sized, To: ?Sized + RefCastCustom<From>> RefCastOkay<&'a mut From> for &'a mut To {
        type CurrentCrate = To::CurrentCrate;
        type Target = To;
    }
    pub type CurrentCrate<From, To> = <To as RefCastOkay<From>>::CurrentCrate;
    pub unsafe fn transmute<From, To>(from: From) -> To {
        let to = unsafe { std::mem::transmute_copy(&from) };
        std::mem::forget(from);
        to
    }
}
struct Value(i32);
#[repr(transparent)]
struct Schema(Value);
const _: () = {
    #[non_exhaustive]
    struct RefCastCurrentCrate {}
    unsafe impl private::RefCastCustom<Value> for Schema { type CurrentCrate = RefCastCurrentCrate; }
};
impl Schema {
    fn ref_cast(value: &Value) -> &Self {
        let _ = private::CurrentCrate::<&Value, &Self> {};
        unsafe { private::transmute::<&Value, &Self>(value) }
    }
    fn ref_cast_mut(value: &mut Value) -> &mut Self {
        let _ = private::CurrentCrate::<&mut Value, &mut Self> {};
        unsafe { private::transmute::<&mut Value, &mut Self>(value) }
    }
}
fn main() {
    let mut v = Value(7);
    println!("{}", Schema::ref_cast(&v).0 .0);
    Schema::ref_cast_mut(&mut v).0 .0 += 1;
    println!("{}", v.0);
}
