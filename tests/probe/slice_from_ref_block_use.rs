// A block's `use std::slice::from_ref;` shadows the module's own `fn from_ref` in that block (#347's review); outside
// it the module's is called
fn from_ref(_: &u8) -> u8 {
    9
}

fn main() {
    let x = 1u8;
    {
        use std::slice::from_ref;
        let s: &[u8] = from_ref(&x);
        println!("{:?}", s);
    }
    println!("{}", from_ref(&x));
}
