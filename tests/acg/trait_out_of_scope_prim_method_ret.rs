// The trait's method returns another type than the primitive's own: where the trait is not in scope, the call and its
// inferred type are the primitive's (a closure's too).
mod t {
    pub trait Ones {
        fn count_ones(&self) -> &'static str;
    }
    impl Ones for u32 {
        fn count_ones(&self) -> &'static str {
            "trait"
        }
    }
    pub fn inside(x: &u32) -> String {
        let c = x.count_ones();
        c.to_uppercase()
    }
}
fn main() {
    let x = 7u32;
    let r = &x;
    let c = r.count_ones();
    let d = c + 1;
    let v: Vec<_> = [1u32, 3].iter().map(|n| n.count_ones()).collect();
    println!("{} {:?} {}", d, v, t::inside(&x));
}
