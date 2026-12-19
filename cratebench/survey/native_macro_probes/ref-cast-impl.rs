use ref_cast::RefCast;

#[repr(transparent)]
#[derive(ref_cast_impl::RefCast)]
struct Raw(u32);

fn main() {
    let value = 42;
    let cast = Raw::ref_cast(&value);
    assert_eq!(cast.0, 42);
    assert!(std::ptr::eq(&cast.0, &value));
}
