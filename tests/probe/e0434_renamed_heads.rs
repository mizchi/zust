// No E0434 for what a fn item does not capture, where flattening rewrote the outer fn's head: two modules with a type
// `P` each make `&P` `&a__P`, and two nested fns named `inner` make one of them `inner__h0`
// - a `let .. else`'s bare capitalized name is a path, not a binding: `let None = o else { .. }` binds nothing, and a
//   nested fn's `None` is the variant
// - a sibling block's `let drop` is not in scope at the nested fn, whose `drop` is the prelude's
mod a {
    pub struct P {
        pub segs: Vec<String>,
    }
    pub fn len(p: &P) -> usize {
        {
            let drop = p.segs.len();
            let _ = drop;
        }
        fn inner(n: usize) -> usize {
            drop(n);
            n + 1
        }
        inner(p.segs.len())
    }
}
mod b {
    pub struct P;
    pub fn two() -> u8 {
        fn inner() -> u8 {
            2
        }
        inner()
    }
}
use a::P;

fn first(_: &P, o: Option<u8>) -> u8 {
    let None = o else { return 0 };
    fn g() -> Option<u8> {
        None
    }
    g().unwrap_or(1)
}

fn name_len(p: &P, o: Option<u8>) -> Option<usize> {
    let (None, n) = (o, 1) else { return Some(0) };
    fn name(p: &P) -> Option<&str> {
        let [s] = p.segs.as_slice() else { return None };
        Some(s.as_str())
    }
    name(p).map(|s| s.len() + n)
}

fn main() {
    let _ = b::P;
    let p = P { segs: vec!["ab".to_string()] };
    println!("{} {}", first(&p, None), first(&p, Some(2)));
    println!("{:?} {:?}", name_len(&p, None), name_len(&p, Some(1)));
    println!("{} {}", a::len(&p), b::two());
}
