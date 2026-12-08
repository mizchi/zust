#[derive(Debug)]
struct ParseError;

type Outcome<T> = Result<T, ParseError>;

struct Variant {
    value: Option<((), u8)>,
    tag: Option<u8>,
    fields: Vec<u8>,
}

fn check(variants: &[Variant]) -> Outcome<()> {
    let has_fields = variants.iter().try_fold(false, |seen, variant| {
        if let Some((_, _value)) = &variant.value {
            ({ return Err(ParseError) });
        } else if let Some(_tag) = &variant.tag {
            ({ return Err(ParseError) });
        } else if variant.fields.is_empty() {
            Ok(seen)
        } else {
            Ok(true)
        }
    })?;
    if has_fields {
        Ok(())
    } else {
        Err(ParseError)
    }
}

fn main() {
    let valid = Variant { value: None, tag: None, fields: vec![1] };
    let invalid = Variant { value: Some(((), 7)), tag: None, fields: vec![2] };
    println!("{:?} {:?}", check(&[valid]), check(&[invalid]));
}
