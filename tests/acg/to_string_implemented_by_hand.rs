// A type that is not Display implements ToString by hand (elliptic-curve's `impl<C> ToString for PublicKey<C>`):
// its own to_string is called, by a method call, through a bound and by the trait's path, beside std's ToString of a
// Display.
use std::fmt;

struct Key<C> {
    bytes: Vec<u8>,
    curve: C,
}

#[allow(clippy::to_string_trait_impl)]
impl<C: Copy + Into<u32>> ToString for Key<C> {
    fn to_string(&self) -> String {
        let hex: Vec<String> = self.bytes.iter().map(|b| format!("{b:02x}")).collect();
        format!("{}:{}", self.curve.into(), hex.join(""))
    }
}

struct Shown(i32);

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{}>", self.0)
    }
}

fn describe<T: ToString>(t: &T) -> String {
    t.to_string()
}

fn main() {
    let k = Key { bytes: vec![1, 171, 255], curve: 7u8 };
    println!("{}", k.to_string());
    println!("{}", describe(&k));
    println!("{}", ToString::to_string(&k));
    println!("{} {} {}", describe(&Shown(3)), describe(&5), "x".to_string());
    let all: Vec<String> = [Shown(1), Shown(2)].iter().map(ToString::to_string).collect();
    println!("{:?}", all);
}
