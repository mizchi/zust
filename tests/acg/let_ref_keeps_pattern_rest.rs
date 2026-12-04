struct D(&'static str);
impl Drop for D { fn drop(&mut self) { println!("drop {}", self.0); } }
fn pair() -> (D, D) { (D("a"), D("b")) }
fn main() {
    {
        let (a, ref b) = (String::from("a"), String::from("b"));
        println!("{} {}", a, b);
    }
    {
        let (a, ref b) = (D("x"), D("y"));
        println!("in {} {}", a.0, b.0);
        drop(a);
        println!("end of block");
    }
    {
        let (a, ref b) = pair();
        println!("in {} {}", a.0, b.0);
        println!("end of block 2");
    }
    more(); println!("{}", early(true)); println!("{}", early(false)); println!("done");
}
struct N(u32);
impl Drop for N { fn drop(&mut self) { println!("drop n{}", self.0); } }
fn three() -> (N, N, N) { (N(1), N(2), N(3)) }
fn more() {
    let (a, ref b, _) = three();
    let c = N(9);
    println!("more {} {} {}", a.0, b.0, c.0);
}
fn early(x: bool) -> u32 {
    let (a, ref b, _) = three();
    if x { return a.0 + b.0; }
    let (_, ref q, w) = (N(4), N(5), N(6));
    println!("early {} {}", q.0, w.0);
    a.0
}
