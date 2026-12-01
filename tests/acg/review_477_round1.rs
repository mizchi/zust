// #477 review: an Option's iterator asked only its length; a nested closure writing through an indexed `&mut` an
// outer closure holds by reference is FnMut
fn call<F: FnMut()>(mut f: F) { f(); f(); }
fn main() {
    let it = Some(3u8).into_iter();
    let n = it.len();
    println!("{}", n);
    let mut buf = [0u8; 3];
    let spans: &mut [u8] = &mut buf;
    let mut outer = || {
        call(|| { spans[0] += 7; });
    };
    outer();
    println!("{:?}", buf);
}
