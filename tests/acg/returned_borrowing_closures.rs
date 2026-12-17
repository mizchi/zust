// Closures returned as `impl Fn() + '_` that borrow what a reference parameter points to: not `move`, they hold
// the reference itself (edition 2021 captures `(*w).0`), whether the body reads the place by a method call or
// through a formatting macro, which takes its arguments by reference
struct W(Vec<u8>, String);

impl W {
    fn len(&self) -> impl Fn() -> usize + '_ {
        || self.0.len()
    }
    fn label(&self) -> impl Fn(usize) -> String + '_ {
        |k| format!("{}{}", self.1, k)
    }
    fn shown(&self) -> impl Fn() -> String + '_ {
        || format!("{:?}", self.0)
    }
}

fn plus_one(w: &W) -> impl Fn() -> usize + '_ {
    || w.0.len() + 1
}

fn both<'a>(s: &'a str, t: &'a str) -> impl Fn() -> usize + 'a {
    || s.len() + t.len()
}

fn scaled<'a>(v: &'a [i64]) -> impl Fn(i64) -> i64 + 'a {
    |x| v.iter().sum::<i64>() * x
}

fn pair<'a>(w: &'a (String, u8)) -> impl Fn() -> String + 'a {
    || format!("{}{x}", w.0, x = w.1)
}

fn bound<'a>(w: &'a (String, u8)) -> impl Fn() -> String + 'a {
    let c = || format!("[{}]", w.0);
    c
}

fn named(w: &String) -> impl Fn() -> String + '_ {
    || format!("{w}", w = w.len())
}

fn main() {
    let w = W(vec![1, 2, 3], "x".to_string());
    let f = w.len();
    println!("{} {} {} {}", f(), plus_one(&w)(), both("ab", "cde")(), w.label()(7));
    println!("{}", w.shown()());
    let v = vec![1i64, 2, 3];
    let g = scaled(&v);
    println!("{} {}", g(2), g(10));
    let p = ("yz".to_string(), 4);
    println!("{} {}", pair(&p)(), bound(&p)());
    let s = "four".to_string();
    println!("{}", named(&s)());
}
