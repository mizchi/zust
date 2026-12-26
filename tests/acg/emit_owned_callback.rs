trait Emit {
    fn emit(&self, out: &mut String);
}

impl Emit for &String {
    fn emit(&self, out: &mut String) {
        out.push_str(*self);
    }
}

struct State<'a> {
    input: &'a String,
    variant: Option<&'a String>,
}

struct Data<'a> {
    name: &'a String,
    variant: Option<&'a String>,
    label: String,
}

impl<'a> State<'a> {
    fn data(&self) -> Data<'a> {
        let name = self.input;
        let (variant, label) = self.variant.map_or_else(
            || {
                let mut label = String::new();
                Emit::emit(&name, &mut label);
                (None, label)
            },
            |v| {
                let mut label = String::new();
                Emit::emit(&name, &mut label);
                Emit::emit(&v, &mut label);
                (Some(v), label)
            },
        );
        Data { name, variant, label }
    }
}

fn main() {
    let input = "Name".to_owned();
    let variant = "Variant".to_owned();
    for v in [None, Some(&variant)] {
        let state = State { input: &input, variant: v };
        let data = state.data();
        println!("{} {} {}", data.name, data.variant.is_some(), data.label);
    }
}
