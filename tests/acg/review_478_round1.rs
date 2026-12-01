// #478 review: From::from of an unsuffixed literal takes the use's type (`let _x: f32 = r`); a Vec<String>-keyed map
// looked up by a &[String] (the slice's elements cloned)
use std::collections::HashMap;
fn main() {
    let r = From::from(1.0);
    let _x: f32 = r;
    let mut m: HashMap<Vec<String>, u8> = HashMap::new();
    m.insert(vec!["a".to_string()], 1);
    let k: &[String] = &["a".to_string()];
    println!("{} {:?}", _x, m.get(k));
}
