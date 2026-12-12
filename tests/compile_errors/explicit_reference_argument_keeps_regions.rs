struct Source<'a>(&'a str);
struct Value<'a>(&'a str);
struct Spanned<T>(T);
struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn new(items: &'a [u8]) -> Self {
        Self(items)
    }
}

fn read<'a>(input: &mut Input<'a>, source: Source<'_>, errors: &mut usize) -> Spanned<Value<'a>> {
    if input.0.is_empty() {
        *errors += 1;
    }
    let _ = source;
    Spanned(Value(core::str::from_utf8(input.0).unwrap()))
}

fn parse<'a>(source: Source<'a>, errors: &mut usize) -> Spanned<Value<'a>> {
    let events = vec![1u8];
    let mut input = Input::new(&events);
    let doc = read(&mut input, source, errors);
    doc
}

fn main() {
    let mut errors = 0;
    let Spanned(Value(parsed)) = parse(Source("text"), &mut errors);
    assert_eq!(parsed, "text");
    assert_eq!(errors, 0);
}
