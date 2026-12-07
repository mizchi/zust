struct Attrs(u32);

impl Attrs {
    fn default_value(&self) -> &u32 {
        &self.0
    }
}

struct Field<'a>(&'a u32);

struct Container<'a> {
    attrs: Attrs,
    fields: Vec<Field<'a>>,
}

fn fields<'a>(input: &'a [u32], default: &u32) -> Vec<Field<'a>> {
    assert_eq!(*default, 1);
    vec![Field(&input[0])]
}

fn container(input: &[u32]) -> Container<'_> {
    let attrs = Attrs(1);
    let fields = fields(input, attrs.default_value());
    Container { attrs, fields }
}

fn main() {
    let input = [41u32];
    let result = container(&input);
    println!("{}", result.attrs.0 + *result.fields[0].0);
}
