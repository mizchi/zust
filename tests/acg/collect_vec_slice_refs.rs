struct Field {
    attrs: Vec<u8>,
}

struct Variant {
    attrs: Vec<u8>,
}

fn count(attrs: &[u8]) -> usize {
    attrs.len()
}

fn generic_count<T>(attrs: &[T]) -> usize {
    attrs.len()
}

fn read(is_enum: bool, fields: &[Field], variants: &[Variant]) -> usize {
    let (fields, variants): (Vec<_>, Vec<_>) = if is_enum {
        (vec![], variants.iter().collect())
    } else {
        (fields.iter().collect(), vec![])
    };
    let attrs: Vec<_> = if is_enum {
        variants.iter().map(|variant| &variant.attrs).collect()
    } else {
        fields.iter().map(|field| &field.attrs).collect()
    };
    let counts: Vec<_> = attrs.iter().map(|attrs| count(attrs)).collect();
    counts[0]
}

fn main() {
    let fields = [Field { attrs: vec![1u8, 2u8] }];
    let variants = [Variant { attrs: vec![3u8] }];
    let attrs = &fields[0].attrs;
    println!("{} {} {}", read(false, &fields, &variants), read(true, &fields, &variants), generic_count(&attrs));
}
