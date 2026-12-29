// a collection of what the closure takes out of the item itself, by an index that is the item's too: it holds the
// borrow of the temporary iterated, unlike `|item| &names[item.at]`
struct Item {
    names: Vec<String>,
    at: usize,
}
fn items() -> Vec<Item> {
    vec![Item { names: vec!["a".to_string()], at: 0 }]
}
fn main() {
    let names: Vec<&String> = items().iter().map(|item| &item.names[item.at]).collect();
    println!("{}", names.len());
}
