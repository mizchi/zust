fn select<'a>(input: &'a u32, attrs: Option<&String>) -> (usize, &'a u32) {
    (attrs.unwrap().len(), input)
}

fn bounce(input: &u32) -> &u32 {
    let attrs = String::from("variant");
    let (len, chosen) = select(input, Some(&attrs));
    assert_eq!(len, 7);
    chosen
}

fn main() {
    println!("{}", bounce(&5));
}
