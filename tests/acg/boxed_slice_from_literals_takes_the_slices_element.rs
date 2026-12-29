// `Box::<[u8]>::from(vec![0; n])`: the literals are the boxed slice's elements, by the turbofish, a qualified path or
// the `let` ("expected `Box<[u8]>`, found `Box<[i32]>`" before; font-kit's freetype.rs)
unsafe fn fill(p: *mut u8) {
    unsafe { *p = 7 };
}

fn main() {
    let mut a = Box::<[u8]>::from(vec![0; 3]);
    unsafe { fill(a.as_mut_ptr() as *mut u8) };
    let a: Box<[u8]> = a;
    println!("{:?} {}", a, std::mem::size_of_val(&a[..]));
    let b = <Box<[u8]>>::from(vec![0; 3]);
    println!("{:?} {}", b, std::mem::size_of_val(&b[..]));
    let c: Box<[u8]> = Box::from(vec![1; 2]);
    println!("{:?} {}", c, std::mem::size_of_val(&c[..]));
    let d: Box<[u8]> = Box::from([1, 2]);
    println!("{:?} {}", d, std::mem::size_of_val(&d[..]));
    let e = Box::<[u16]>::from([1, 2]);
    println!("{:?} {}", e, std::mem::size_of_val(&e[..]));
    let f = <Box<[f32]> as From<_>>::from(vec![1.5, 2.0]);
    println!("{:?} {}", f, std::mem::size_of_val(&f[..]));
}
