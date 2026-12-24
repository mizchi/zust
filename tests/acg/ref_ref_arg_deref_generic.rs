// #2141: an argument that is a reference to a reference (`&&[u16; 3]`, `&&Vec<u16>`, `&mut &mut Vec<u8>`) is
// deref-coerced to a generic `&X<_>` / `&mut X<_>` parameter, its type parameter taken from the type under the
// references (aes's soft backend's `encrypt(&self.rk, ..)`, zstd-safe's `Vec::set_len(self, n)` in `impl WriteBuf for
// &mut Vec<u8>`)
use std::rc::Rc;
fn total<W: Copy + Into<u64>>(rk: &[W; 3]) -> u64 {
    rk.iter().map(|&w| w.into()).sum()
}
fn first<W: Copy>(v: &Vec<W>) -> W {
    v[0]
}
fn clear(v: &mut &mut Vec<u8>) {
    Vec::clear(v)
}
fn total_s<W: Copy + Into<u64>>(rk: &[W]) -> u64 {
    rk.iter().map(|&w| w.into()).sum()
}
trait WriteBuf {
    fn capacity(&self) -> usize;
    unsafe fn filled_until(&mut self, n: usize);
}
impl WriteBuf for &mut Vec<u8> {
    fn capacity(&self) -> usize { Vec::capacity(self) }
    unsafe fn filled_until(&mut self, n: usize) { Vec::set_len(self, n) }
}
fn main() {
    let a = [1u16, 2, 3];
    let rk = &a;
    println!("{}", total(&rk));
    println!("{}", total(&&a));
    let v = vec![1u16, 2];
    println!("{} {}", first(&&v), first(&&&v));
    let vb = vec![1u8, 2];
    let r = &&vb;
    println!("{}", Vec::len(r));
    let mut w = vec![1u8, 2];
    let mut m = &mut w;
    clear(&mut m);
    println!("{}", w.len());
    let mut w2 = vec![1u8, 2];
    let m2 = &mut &mut w2;
    Vec::<u8>::clear(m2);
    println!("{}", w2.len());
    let bx: Box<[u16; 3]> = Box::new([1, 2, 3]);
    println!("{}", total(&bx));
    let rc = Rc::new(vec![1u8, 2]);
    println!("{}", Vec::len(&rc));
    println!("{}", total_s(&&v));
    let mut buf: Vec<u8> = Vec::with_capacity(4);
    let mut wb = &mut buf;
    unsafe {
        wb.as_mut_ptr().write(9);
        wb.filled_until(1);
    }
    println!("{} {:?}", wb.capacity() >= 4, buf);
}
