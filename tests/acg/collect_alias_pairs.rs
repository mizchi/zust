type R<T> = Result<T, String>;

fn read(fields: &[(String, u32, u32)], named: &[(String, u8)], values: &[u8], by_name: bool) -> R<()> {
    let bad = || "missing".to_string();
    let pairs: Vec<_> = match by_name {
        true if named.len() == fields.len() => named.iter().map(|(name, value)| {
            let field = fields.iter().find(|(field, ..)| field == name).ok_or_else(bad)?;
            Ok((field, value))
        }).collect::<R<_>>()?,
        false if values.len() == fields.len() => fields.iter().zip(values).collect(),
        _ => return Err(bad()),
    };
    for ((_, ty, at), value) in pairs {
        println!("{} {} {}", ty, at, value);
    }
    Ok(())
}

fn main() {
    let fields = [("x".to_owned(), 2, 7)];
    println!("{:?}", read(&fields, &[("x".to_owned(), 1)], &[8], true));
    println!("{:?}", read(&fields, &[("y".to_owned(), 4)], &[8], true));
    println!("{:?}", read(&fields, &[], &[8], false));
}
