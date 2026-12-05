struct W(u32);
impl W {
    fn get(&self) -> &W {
        self
    }
    #[allow(dead_code)]
    fn trace(&self, n: u32) {
        println!("trace {n}");
    }
}
fn main() {
    let w = W(1);
    let _n = 3;
    #[cfg(feature = "nope")]
    unsafe { w.get() }.trace(_n);
    #[cfg(feature = "nope")]
    { w.get() }.trace(_n);
    #[cfg(not(feature = "nope"))]
    unsafe { w.get() }.trace(_n + 1);
    #[cfg(feature = "nope")]
    match w.0 { _ => w.get() }.trace(9);
    #[cfg(feature = "nope")]
    if w.0 == 1 { w.get() } else { w.get() }.trace(9);
    println!("{}", w.0);
}
