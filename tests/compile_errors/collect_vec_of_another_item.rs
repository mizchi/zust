fn main() {
    let names = vec![String::from("a"), String::from("b")];
    let ids: Vec<u32> = names.into_iter().collect();
    println!("{:?}", ids);
}
