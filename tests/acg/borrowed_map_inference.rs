use std::collections::HashMap;

fn main() {
    let mut labels = HashMap::new();
    for name in ["one", "two", "one"] {
        if labels.contains_key(name) {
            continue;
        }
        labels.insert(name.to_owned(), name.len());
    }
    println!("{} {}", labels.len(), labels["one"]);

    let mut bytes = HashMap::new();
    let query: &[u8] = b"key";
    if bytes.get(query).is_none() {
        bytes.insert(query.to_vec(), 7);
    }
    println!("{}", bytes.get(query).unwrap());

    let names = vec![b"ab".to_vec(), b"_".to_vec(), b"ab".to_vec()];
    let mut seen = HashMap::new();
    for name in &names {
        if name != b"_" && seen.insert(name, ()).is_some() {
            println!("duplicate {}", name.len());
        }
    }
}
