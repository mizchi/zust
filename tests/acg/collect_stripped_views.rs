fn trim<'a>(mut docs: Vec<&'a str>) -> Vec<&'a str> {
    if !docs.is_empty() {
        let pattern = " ".repeat(2);
        docs = docs.iter().map(|doc| doc.strip_prefix(&pattern).unwrap_or(doc)).collect();
    }
    docs
}

fn main() {
    println!("{:?}", trim(vec!["  a", "b"]));
}
