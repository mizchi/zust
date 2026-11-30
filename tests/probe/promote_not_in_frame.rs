// Values promoted to static data are not built in the frame (#433): each fn returns a reference to 200 KB of data
// and runs on a thread whose stack is 64 KiB, which a copy of the data in the frame would overflow
struct S {
    a: [u8; 200_000],
    b: u8,
}
const C: [u16; 100_000] = [5; 100_000];
fn bytes() -> &'static [u8; 200_000] {
    &[1u8; 200_000]
}
fn words() -> &'static [u32; 50_000] {
    &[7u32; 50_000]
}
fn in_struct() -> &'static S {
    &S { a: [2; 200_000], b: 3 }
}
fn in_tuple() -> &'static ([u8; 200_000], u8) {
    &([4; 200_000], 5)
}
fn nested() -> &'static [[u8; 1000]; 200] {
    &[[6; 1000]; 200]
}
fn behind_ref() -> &'static &'static [u8; 200_000] {
    &&[8; 200_000]
}
fn named() -> &'static [u16; 100_000] {
    &C
}
fn slice() -> &'static [u8] {
    &[9; 200_000]
}
fn main() {
    let t = std::thread::Builder::new().stack_size(64 * 1024).spawn(|| {
        let s: u64 = bytes().iter().map(|&x| x as u64).sum::<u64>()
            + words().iter().map(|&x| x as u64).sum::<u64>()
            + in_struct().a[199_999] as u64
            + in_struct().b as u64
            + in_tuple().0[0] as u64
            + in_tuple().1 as u64
            + nested()[199][999] as u64
            + behind_ref()[5] as u64
            + named()[99_999] as u64
            + slice().len() as u64;
        s
    });
    println!("{}", t.unwrap().join().unwrap());
}
