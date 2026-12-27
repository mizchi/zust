// A comparison method on a number, `x.eq(&y)` / `x.ne(&y)`, beside a program's trait with a method of the name that
// only other types implement (a dependency's `fn eq` for its own struct): std's PartialEq / PartialOrd of the number,
// its operator (image's `new_kernel.last().unwrap().eq(&zeros)` in a generic fn instantiated with u32 and f32)
trait Near {
    fn eq(&self, o: &Self) -> bool;
    fn lt(&self, o: &Self) -> bool;
}
struct P(f32);
impl Near for P {
    fn eq(&self, o: &P) -> bool {
        (self.0 - o.0).abs() < 0.1
    }
    fn lt(&self, o: &P) -> bool {
        self.0 + 0.1 < o.0
    }
}
fn trim<I: Copy + PartialEq>(k: &[I], zero: I) -> usize {
    let mut v = k.to_vec();
    while v.len() > 1 && v.last().unwrap().eq(&zero) {
        v.pop();
    }
    v.len()
}
fn main() {
    let a = 3u32;
    let v = vec![1u32, 3];
    println!("{} {} {} {}", v.last().unwrap().eq(&a), 2.5f32.ne(&2.5), P(1.0).eq(&P(1.05)), P(1.0).lt(&P(1.05)));
    println!("{} {} {}", 'a'.lt(&'b'), (&7i64).ge(&&8), v[0].eq(&1));
    println!("{} {}", trim(&[1u32, 0, 0], 0), trim(&[1.5f32, 0.0], 0.0));
}
