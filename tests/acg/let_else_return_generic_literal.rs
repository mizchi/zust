use std::marker::PhantomData;
struct Parts<'a, T: ?Sized, F> {
    len: u32,
    contents: &'a [u8],
    format: PhantomData<(&'a T, F)>,
}
impl<'a, T: ?Sized, F> Parts<'a, T, F> {
    fn split(n: u32, contents: &'a [u8]) -> Result<Self, ()> {
        let Some(len) = n.checked_sub(1) else {
            return Ok(Parts { len: 0, contents: &[], format: PhantomData });
        };
        Ok(Parts { len, contents, format: PhantomData })
    }
    unsafe fn unchecked(n: u32, contents: &'a [u8]) -> Self {
        let Some(len) = n.checked_sub(1) else {
            return Parts { len: 0, contents: &[], format: PhantomData };
        };
        Parts { len, contents, format: PhantomData }
    }
}
fn original_binding(value: u16) -> u16 {
    let Some(value) = None::<u8> else { return value };
    u16::from(value)
}
fn main() {
    let parts = Parts::<str, u8>::split(0, &[31]).unwrap();
    let checked = Parts::<str, u8>::split(2, &[33]).unwrap();
    let empty = unsafe { Parts::<str, u8>::unchecked(0, &[31]) };
    println!("{} {} {} {} {}", parts.len, checked.len, checked.contents[0], empty.len, original_binding(31));
}
