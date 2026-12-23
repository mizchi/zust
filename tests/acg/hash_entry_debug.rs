use std::collections::HashMap;

fn main() {
    let mut map = HashMap::<&str, i32>::new();
    println!("{:?}", map.entry("new"));
    map.insert("existing", 7);
    println!("{:?}", map.entry("existing"));
}
