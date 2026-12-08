// x.into() of a struct with a parameter left open, into the same struct: only From<T> for T applies (rustix's
// syscall! arguments, `pass_usize(n).into()` given where `ArgReg<'_, A1>` is taken)
use std::marker::PhantomData;
pub trait ArgNumber {}
pub struct A0(());
pub struct A1(());
impl ArgNumber for A0 {}
impl ArgNumber for A1 {}
pub struct ArgReg<'a, Num: ArgNumber> {
    raw: *mut u8,
    _p: PhantomData<(&'a (), Num)>,
}
fn raw_arg<'a, Num: ArgNumber>(raw: *mut u8) -> ArgReg<'a, Num> {
    ArgReg { raw, _p: PhantomData }
}
fn pass_usize<'a, Num: ArgNumber>(t: usize) -> ArgReg<'a, Num> {
    raw_arg(t as *mut _)
}
impl<'a, Num: ArgNumber, T> From<*mut T> for ArgReg<'a, Num> {
    fn from(c: *mut T) -> Self {
        raw_arg(c.cast())
    }
}
fn slice<'a, T, Num0: ArgNumber, Num1: ArgNumber>(v: &'a [T]) -> (ArgReg<'a, Num0>, ArgReg<'a, Num1>) {
    (raw_arg(v.as_ptr() as *mut u8), pass_usize(v.len()))
}
fn syscall2(a0: ArgReg<'_, A0>, a1: ArgReg<'_, A1>) -> usize {
    a0.raw as usize + a1.raw as usize
}
fn main() {
    let buf = (8usize as *mut u8, 5usize);
    println!("{}", syscall2(buf.0.into(), pass_usize(buf.1).into()));
    let v = [1u8, 2, 3];
    let (addr, len) = slice(&v);
    println!("{}", syscall2(addr.into(), len.into()) - v.as_ptr() as usize);
}
