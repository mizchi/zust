use std::collections::HashMap;

fn main() {
    let mut a = HashMap::new();
    a.insert(1u8, String::from("old"));
    let mut b = HashMap::new();
    b.insert(1u8, String::from("new"));
    b.insert(2u8, String::from("second"));
    HashMap::extend(&mut a, *Box::new(b));
    a.extend(std::iter::once((3u8, String::from("third"))));
    a.extend([(4u8, String::from("fourth"))]);
    for key in 1u8..5 {
        println!("{}", a.get(&key).unwrap());
    }
}
