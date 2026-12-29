use std::io::Read;

trait Shape {
    fn area(&self) -> u32;
    fn grow(&mut self, by: u32);
    fn name(&self) -> String {
        "shape".to_string()
    }
}

struct Sq(u32);
impl Shape for Sq {
    fn area(&self) -> u32 {
        self.0 * self.0
    }
    fn grow(&mut self, by: u32) {
        self.0 += by;
    }
}

// A path call through a type parameter that the caller makes a trait object.
fn via<S: Shape + ?Sized>(s: &S) -> (u32, String) {
    (S::area(s), S::name(s))
}

fn grow_twice<S: Shape + ?Sized>(s: &mut S) -> u32 {
    S::grow(s, 1);
    S::grow(&mut *s, 1);
    S::area(s)
}

fn rd<R: Read + ?Sized>(r: &mut R, b: &mut [u8]) -> usize {
    R::read(r, b).unwrap()
}

// A `&mut dyn Read` used as a `dyn Read`: its table holds std's
// `impl Read for &mut R` with R the object.
fn fill(rd: &mut dyn Read) -> usize {
    let mut buf = [0u8; 3];
    rd.read(&mut buf).unwrap()
}

fn main() {
    let s: &dyn Shape = &Sq(3);
    println!("{:?}", via(s));
    let mut b: Box<dyn Shape> = Box::new(Sq(2));
    println!("{}", grow_twice(&mut *b));
    println!("{:?}", via(&*b));

    let mut src: &[u8] = b"hello";
    let mut r: &mut dyn Read = &mut src;
    println!("{}", fill(&mut r));
    let mut buf = [0u8; 2];
    println!("{} {:?}", rd(r, &mut buf), buf);
    let mut shared: &[u8] = b"wxyz";
    let mut r2: &mut (dyn Read + Send + Sync) = &mut shared;
    println!("{}", fill(&mut r2));
    let mut owned: Box<dyn Read + Send> = Box::new(&b"ab"[..]);
    println!("{}", fill(&mut owned));
    println!("{}", rd(&mut *owned, &mut buf));
}
