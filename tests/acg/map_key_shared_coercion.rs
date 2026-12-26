use std::collections::HashMap;
fn lookup<'a>(
    items: &'a HashMap<&'a String, Vec<(&'a str, &'a i32)>>,
) -> (
    HashMap<&'a String, (&'a str, &'a i32)>,
    Vec<(&'a String, &'a [(&'a str, &'a i32)])>,
) {
    let map = items
        .iter()
        .map(|(k, v)| (k.as_str(), (k, v)))
        .collect::<HashMap<_, _>>();
    let mut found: HashMap<&'a String, (&'a str, &'a i32)> = HashMap::new();
    let mut extra: Vec<(&'a String, &'a [(&'a str, &'a i32)])> = Vec::new();
    if let Some((key, value)) = map.get("red") {
        match value.as_slice() {
            [] => unreachable!(),
            [first, ..] => {
                found.insert(key, *first);
                extra.push((*key, value.as_slice()));
            }
        }
    }
    (found, extra)
}
fn main() {
    let name = String::from("red");
    let mut src = HashMap::new();
    src.insert(&name, vec![("blue", &3)]);
    println!("{:?}", lookup(&src));
}
