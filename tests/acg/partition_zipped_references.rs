fn main() {
    let a = vec![1, 2];
    let b = vec![String::new(), String::from("hello")];
    let (left, right): (Vec<_>, Vec<_>) =
        a.iter().zip(&b).partition(|(_, fields)| fields.is_empty());
    println!("{:?} {:?}", left, right);
}
