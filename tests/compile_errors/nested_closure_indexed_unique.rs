// #477 review: a nested closure that borrows uniquely through an indexed `&mut` an outer closure holds by reference is FnMut
fn main() {
    let mut buf = [0u8; 3];
    let spans: &mut [u8] = &mut buf;
    let mut outer = || {
        let a = || { let x = &mut spans[0]; *x = 1; };
        a();
    };
    outer();
    println!("{:?}", buf);
}
