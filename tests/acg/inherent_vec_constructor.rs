trait Construct {
    fn new() -> Self;
}

impl Construct for Vec<u8> {
    fn new() -> Self {
        let mut bytes: Vec<u8> = Vec::new();
        bytes.push(19);
        bytes
    }
}

impl Construct for String {
    fn new() -> Self {
        String::from("trait")
    }
}

fn main() {
    let words: Vec<u32> = Vec::new();
    let bytes = <Vec<u8> as Construct>::new();
    let text = String::new();
    let from_trait = <String as Construct>::new();
    println!("{} {} {} {}", words.len(), bytes[0], text.len(), from_trait);
}
