// `r.clone()` of a reference to a reference copies the inner reference (`<&X as Clone>::clone`, the receiver as it
// is, before any deref), and in generic code the written type's bounds choose: `t.clone()` of `t: &T` is the T with
// `T: Clone` (also when T is a reference), and the `&T` without it.
#[derive(Clone, Debug)]
struct S(u8);
struct NoClone(u8);

fn by_bound<T: Clone>(t: &T) -> T {
    t.clone()
}

fn no_bound<T>(t: &T) -> &T {
    t.clone()
}

struct W<T>(T);
impl<T: Clone> Clone for W<T> {
    fn clone(&self) -> Self {
        W(self.0.clone())
    }
}

fn main() {
    let x = 7i32;
    let r = &&x;
    let a: &i32 = r.clone();
    let rx = &x;
    let b: &&i32 = (&&rx).clone();
    let c: i32 = (&mut &x).clone();
    println!("{} {} {}", a, b, c);
    let s = S(1);
    let rs: &S = (&&s).clone();
    let n = NoClone(2);
    let rn: &NoClone = (&&n).clone();
    println!("{:?} {}", rs, rn.0);
    let t: &i32 = by_bound(&&x);
    let u: i32 = by_bound(&x);
    let st: String = by_bound(&String::from("hi"));
    let sr: &str = by_bound(&"there");
    println!("{} {} {} {}", t, u, st, sr);
    let v: &i32 = no_bound(&x);
    println!("{}", v);
    let w = W(&x).clone();
    let w2 = W(String::from("w")).clone();
    println!("{} {}", w.0, w2.0);
}
