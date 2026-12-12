struct Copier;

impl Copier {
    fn copy<Q: Copy>(&self, input: &Q) -> Option<Q> {
        Some(*input)
    }
}

fn main() {
    let text = String::from("data");
    let inner = Some(text.as_str());
    let argument = &inner;
    let output = Copier.copy(argument).unwrap();
    drop(text);
    assert_eq!(output, Some("data"));
}
