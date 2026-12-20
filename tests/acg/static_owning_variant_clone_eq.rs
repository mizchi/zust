// Statics of types with an owning variant (jiff's `TimeZone` names): cloned more than once, a field of one cloned,
// compared with `==` either way round and against a temporary; reading a static never moves out of it
#[derive(Clone, Debug, PartialEq)]
enum K { A([u8; 3]), H(Box<str>) }
#[derive(Clone, Debug, PartialEq)]
struct W { k: K }
#[derive(Clone, Debug, PartialEq)]
struct G<const N: usize> { k: K }
static X: K = K::A(*b"UTC");
static Y: W = W { k: K::A(*b"abc") };
static Z: G<3> = G { k: K::A(*b"zzz") };
static mut COUNT: u32 = 0;
fn main() {
    let a = X.clone();
    let b = Y.clone();
    let c = Z.clone();
    let d = Y.k.clone();
    let e = Y.clone();
    println!("{:?} {:?} {:?} {:?} {:?}", a, b, c, d, e);
    println!("{} {} {}", X == a, a == X, Y == b);
    println!("{} {}", X == K::H("x".into()), Y.k == X);
    unsafe { COUNT += 1; let n = COUNT; println!("{n}"); }
}
