// `Rc::make_mut` in a program that writes no `clone`: make_mut's body clones the value (here a tuple with a String,
// which needs drop glue), so the prelude takes the clone helper codegen calls for it, though only the in-place branch
// runs
use std::rc::Rc;

fn main() {
    let mut a = Rc::new((String::from("x"), 1));
    Rc::make_mut(&mut a).0.push('y');
    Rc::make_mut(&mut a).1 += 1;
    println!("{} {} {}", a.0, a.1, Rc::strong_count(&a));
}
