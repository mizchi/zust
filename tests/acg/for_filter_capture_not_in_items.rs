// A `for` loop's items over `iter().filter(pred)` hold what the iterated slice holds, not what the predicate
// captures: `self` may be borrowed mutably after (clap_builder's HelpTemplate::write_args)
use std::collections::BTreeMap;
struct Arg { name: String, long: bool }
fn show(use_long: bool, a: &Arg) -> bool { use_long || !a.long }
struct H { use_long: bool, out: String }
impl H {
    fn write_arg(&mut self, a: &Arg) { self.out.push_str(&a.name); self.out.push(' '); }
    fn write_args(&mut self, args: &[&Arg]) {
        let mut ord_v = BTreeMap::new();
        for &arg in args.iter().filter(|arg| show(self.use_long, arg)) {
            ord_v.insert(arg.name.clone(), arg);
        }
        for (_, arg) in ord_v.iter() {
            self.write_arg(arg);
        }
    }
}
fn main() {
    let a = Arg { name: "b".into(), long: false };
    let b = Arg { name: "a".into(), long: true };
    let mut h = H { use_long: false, out: String::new() };
    h.write_args(&[&a, &b]);
    h.use_long = true;
    h.write_args(&[&a, &b]);
    println!("{}", h.out);
}
