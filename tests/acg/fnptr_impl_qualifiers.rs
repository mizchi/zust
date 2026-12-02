// Impls for fn pointer types that differ only in `unsafe` or their ABI are for other types: no conflict
// (zerocopy's `FromZeros for Option<fn(..) -> M>`, `.. for Option<unsafe fn(..) -> M>`). A bound no fn pointer type
// meets keeps a blanket impl from overlapping one for an fn pointer type (`impl<T: Imm> Imm for Option<T>` beside
// `impl<M> Imm for Option<fn() -> M>`)
trait Fz {
    fn j() -> u32;
}
impl<M> Fz for Option<fn() -> M> {
    fn j() -> u32 {
        1
    }
}
impl<M> Fz for Option<unsafe fn() -> M> {
    fn j() -> u32 {
        2
    }
}
impl<M> Fz for Option<extern "C" fn() -> M> {
    fn j() -> u32 {
        3
    }
}
impl<A, M> Fz for Option<fn(A) -> M> {
    fn j() -> u32 {
        4
    }
}

trait Imm {
    fn k() -> u32;
}
impl Imm for u8 {
    fn k() -> u32 {
        8
    }
}
impl<T: Imm> Imm for Option<T> {
    fn k() -> u32 {
        1 + T::k()
    }
}
impl<M> Imm for Option<fn() -> M> {
    fn k() -> u32 {
        100
    }
}
impl<A, M> Imm for Option<unsafe fn(A) -> M> {
    fn k() -> u32 {
        200
    }
}

fn main() {
    println!("{} {}", <Option<fn() -> u8> as Fz>::j(), <Option<fn(u8) -> u8> as Fz>::j());
    println!("{} {} {}", <Option<u8> as Imm>::k(), <Option<fn() -> u8> as Imm>::k(), <Option<unsafe fn(u8) -> u8> as Imm>::k());
}
