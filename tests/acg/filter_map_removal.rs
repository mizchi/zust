use std::collections::HashMap;
struct Link<'a> {
    name: &'a str,
}
fn rows<'a>(s: &'a str) -> Vec<Vec<Link<'a>>> {
    let keys = vec![Some(s)];
    let values = vec![Some(s)];
    let mut links = HashMap::new();
    links.insert((Some(s), Some(s)), Link { name: s });
    let mut rows = Vec::new();
    for value in values.iter() {
        let row = keys
            .iter()
            .filter_map(|k| links.remove(&(*k, *value)))
            .collect::<Vec<_>>();
        rows.push(row);
    }
    let keys = keys.into_iter().collect::<Option<Vec<_>>>();
    println!("{}", keys.unwrap().len());
    rows
}
fn main() {
    println!("{}", rows("a")[0][0].name);
}
