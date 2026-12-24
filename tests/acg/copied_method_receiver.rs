struct Link<'a> {
    name: &'a str,
}

fn rows(s: &str) -> Vec<Option<Link<'_>>> {
    let values = vec![Some(s), None];
    let mut rows = Vec::new();
    for value in values.iter() {
        rows.push(value.map(|name| Link { name }));
    }
    drop(values);
    rows
}

fn main() {
    let name = String::from("first");
    let rows = rows(&name);
    println!("{} {}", rows[0].as_ref().unwrap().name, rows[1].is_none());
}
