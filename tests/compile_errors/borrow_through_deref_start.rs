use std::rc::Rc;

fn main() {
    let p;
    {
        let b = Rc::new((1u8, vec![2u8]));
        p = &(*b).1[0];
    }
    println!("{p}");
}
