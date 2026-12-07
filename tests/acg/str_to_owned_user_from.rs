struct Wrapper(u32);

impl From<Wrapper> for String {
    fn from(value: Wrapper) -> String { value.0.to_string() }
}

fn main() {
    let first = "alpha".to_owned();
    let second = "beta".to_string();
    let third: String = Wrapper(41).into();
    println!("{first} {second} {third}");

    let mut values = std::collections::HashMap::<String, i32>::new();
    values.insert(first, 13);
    println!("{:?}", values.get("alpha"));
}
