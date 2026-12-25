trait Pick<R> {
    fn pick(&self) -> R;
}
impl Pick<u8> for Vec<u32> {
    fn pick(&self) -> u8 {
        7
    }
}
impl Pick<bool> for Vec<char> {
    fn pick(&self) -> bool {
        true
    }
}
impl Pick<i16> for Vec<u8> {
    fn pick(&self) -> i16 {
        42
    }
}
fn main() {
    let mut v = Vec::new();
    let mut mid = vec![];
    let mut out = vec![];
    out.push(mid.pick());
    mid.push(v.pick());
    v.push(4u32);
    println!("{:?}", out);
}
