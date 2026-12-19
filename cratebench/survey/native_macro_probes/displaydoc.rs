#[derive(displaydoc::Display)]
/// value {0}
struct Example(u32);

fn main() {
    let rendered = Example(42).to_string();
    assert_eq!(rendered.as_str(), "value 42");
}
