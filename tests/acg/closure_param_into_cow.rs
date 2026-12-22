// A closure's parameter that only its calls give a type to, passed to a Cow constructor
// (target-lexicon's `|name, t| .. Cow::Borrowed(name)`)
use std::borrow::Cow;

struct T {
    major: u32,
}

#[derive(Clone, Debug)]
struct P(u8);

impl std::fmt::Display for P {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "P{}", self.0)
    }
}

fn main() {
    let v = |name| Cow::Borrowed(name);
    println!("{}", v("a"));
    println!("{}", v("b").into_owned() + "!");

    let w = |name, t| if let Some(T { major }) = t { Cow::Owned(format!("{}{}", name, major)) } else { Cow::Borrowed(name) };
    println!("{} {}", w("macos", Some(T { major: 14 })), w("ios", None));

    let o = |s| Cow::Owned(s);
    let c: Cow<str> = o(String::from("x"));
    println!("{} {}", c, matches!(c, Cow::Owned(_)));

    let b = |xs| Cow::Borrowed(xs);
    let s = b(&[1, 2, 3][..]);
    println!("{:?} {}", s, s.len());

    let n = |x| Cow::Borrowed(x);
    let k = n(&5u8);
    println!("{} {} {:?}", k, *k + 1, k);
    let o: Cow<u8> = Cow::Owned(7);
    println!("{} {:?} {:>3}|", o, o, o);
    let np = |x| Cow::Borrowed(x);
    let q = np(&P(4));
    println!("{} {:?}", q, q);

    let mut m = v("m");
    m.to_mut().push('n');
    println!("{}", m);
}
