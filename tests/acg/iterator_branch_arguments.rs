struct Field {
    name: String,
}

fn count(fields: &[Field], empty: bool) -> usize {
    let matches = |i: usize, name| fields[i].name == name;
    let skip = |name| name != fields[0].name;
    let a = fields.iter().chain(if empty { &[][..] } else { fields });
    let b = fields.iter().zip(if empty { &[] } else { fields });
    assert!(matches(0, "first") && skip("last"));
    a.count() + b.count()
}

fn main() {
    let fields = [Field { name: "first".to_owned() }];
    println!("{} {}", count(&fields, true), count(&fields, false));
}
