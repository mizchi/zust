struct Envelope<'a> {
    note: String,
    text: &'a str,
}

fn text<'a>(envelope: &Envelope<'a>) -> &'a str {
    envelope.text
}

fn main() {
    let input = String::from("contents");
    let envelope = Envelope {
        note: String::from("temporary envelope"),
        text: input.as_str(),
    };
    let reference = &envelope;
    assert!(!reference.note.is_empty());
    let result = text(reference);
    drop(envelope);
    println!("{result}");
}
