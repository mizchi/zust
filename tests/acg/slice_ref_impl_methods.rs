// Methods of impls for `&[u8]`: the impl's own (`data.at(&mut o)`) and a trait's default taking the reference by
// value (`data.read::<u8>(&mut o)`), whose arguments fix an integer literal's type. The default comes before std's
// `impl Read for &[u8]` (its `read(&mut self)` takes `&mut &[u8]`, a later probe step) where the trait is in scope,
// and std's is the call where only `io::Read` is
trait Pod: Copy {}
impl Pod for u8 {}
trait ReadRef<'a>: Copy {
    fn bytes(self, offset: &mut u64, n: u64) -> Result<&'a [u8], ()>;
    fn read<T: Pod>(self, offset: &mut u64) -> Result<&'a T, ()> {
        let b = self.bytes(offset, 1)?;
        Ok(unsafe { &*(b.as_ptr() as *const T) })
    }
    fn at(self, offset: &mut u64) -> u8;
}
impl<'a> ReadRef<'a> for &'a [u8] {
    fn bytes(self, offset: &mut u64, n: u64) -> Result<&'a [u8], ()> {
        let start = *offset as usize;
        *offset += n;
        self.get(start..start + n as usize).ok_or(())
    }
    fn at(self, offset: &mut u64) -> u8 {
        *offset += 1;
        self[0]
    }
}
struct Cache<X>(X);
impl<'a, X: std::io::Read> ReadRef<'a> for &'a Cache<X> {
    fn bytes(self, _: &mut u64, _: u64) -> Result<&'a [u8], ()> {
        Err(())
    }
    fn at(self, _: &mut u64) -> u8 {
        0
    }
}
mod other {
    use std::io::Read;
    pub fn first_two(mut r: &[u8]) -> usize {
        let mut buf = [0u8; 2];
        r.read(&mut buf).unwrap()
    }
}
fn generic<'d, R: ReadRef<'d>>(data: R) -> u8 {
    let mut tail = 0;
    let h = data.read::<u8>(&mut tail).unwrap();
    *h + tail as u8
}
fn main() {
    println!("{}", other::first_two(&[1, 2, 3]));
    let data: &[u8] = &[5, 6, 7];
    let mut o1 = 0;
    let a = data.at(&mut o1);
    let mut offset = 0;
    let h = data.read::<u8>(&mut offset).unwrap();
    let h2 = data.read::<u8>(&mut offset).unwrap();
    println!("{} {} {} {} {}", a, o1, h, h2, offset);
    println!("{}", generic(data));
}
