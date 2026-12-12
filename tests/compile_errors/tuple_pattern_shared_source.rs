fn main() {
    let owner = String::from("one");
    let view = owner.as_str();
    if let (Some(_), Some(keep)) = (Some(view), Some(view)) {
        drop(owner);
        println!("{keep}");
    }
}
