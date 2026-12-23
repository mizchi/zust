// A range of a block that gives a variable away, `&({ xs })[..]`, keeps the value the block gave while the variable is
// assigned again in the same statement, and each value is dropped once
struct L(&'static str);
impl Drop for L { fn drop(&mut self) { println!("drop {}", self.0); } }
fn two(a: &[L], b: &[L]) { println!("{} {}", a[0].0, b[0].0); }
fn strs(a: &str, b: &str) { println!("{a} {b}"); }
fn main() {
    let mut xs = vec![L("a")];
    two(&({ xs })[..], &({ xs = vec![L("b")]; vec![L("c")] })[..]);
    println!("{}", xs[0].0);
    let t = true;
    let mut ys = vec![L("d")];
    two(&(if t { ys } else { vec![] })[..], &({ ys = vec![L("e")]; vec![L("f")] })[..]);
    println!("{}", ys[0].0);
    let mut zs = [L("g")];
    two(&({ zs })[..], &({ zs = [L("h")]; vec![L("i")] })[..]);
    println!("{}", zs[0].0);
    let mut s = "s".to_string();
    strs(&({ s })[..], &({ s = "n".to_string(); "m".to_string() })[..]);
    println!("{s}");
    for k in ["p"] {
        let mut v = vec![L(k)];
        two(&({ let _z = 1; v })[..], &({ v = vec![L("q")]; vec![L("r")] })[..]);
        println!("{}", v[0].0);
        let mut s = k.to_string();
        strs(&({ let _z = 1; s })[..], &({ s = "n".to_string(); "m".to_string() })[..]);
        println!("{s}");
    }
}
