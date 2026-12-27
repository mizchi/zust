mod report {
    const W: usize = 6;
    const PREC: usize = 2;
    const X: usize = 42;
    pub fn show() {
        let n = 3.25;
        println!("[{X:W$?}] [{n:>W$.PREC$}]");
        println!("{{n:W$}} W$ [{X:W$}]", W = 3);
        println!("{X:0W$}");
    }
}
fn main() {
    report::show();
}
