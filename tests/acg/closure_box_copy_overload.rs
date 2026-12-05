// A closure's call of a by-value method: a `Copy` value is copied out of its Box, which the closure only borrows;
// a value that is not Copy moves the Box. The overload of the receiver's own instance decides it
// (`S<Vec<u8>>::inspect(&self)` beside `S<String>::inspect(self)`). And `Box::into_raw` as a value at an unsized
// pointee, `Box<[u8]>`.
#[derive(Clone, Copy, Debug)]
struct C {
    a: u32,
}
impl C {
    fn read(self) -> u32 {
        self.a
    }
}
struct Task {
    n: u32,
}
impl Task {
    fn run(self) -> u32 {
        self.n
    }
}
struct S<T> {
    v: T,
}
impl S<String> {
    fn inspect(self) -> usize {
        self.v.len()
    }
}
impl S<Vec<u8>> {
    fn inspect(&self) -> usize {
        self.v.len()
    }
}
fn main() {
    let b = Box::new(C { a: 4 });
    let f = || b.read();
    println!("{} {:?}", f(), b);
    let t = Box::new(Task { n: 2 });
    let g = || t.run();
    println!("{}", g());
    let s = S { v: vec![1u8, 2] };
    let h = || s.inspect();
    println!("{} {}", h(), s.v.len());
    let u = S { v: String::from("abc") };
    let k = || u.inspect();
    println!("{}", k());
    let bs: Vec<Box<[u8]>> = vec![vec![1u8, 2].into_boxed_slice(), vec![3].into_boxed_slice()];
    let ps: Vec<*mut [u8]> = bs.into_iter().map(Box::into_raw).collect();
    for p in ps {
        let b = unsafe { Box::from_raw(p) };
        println!("{:?}", b);
    }
}
