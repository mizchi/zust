use std::collections::HashMap;

struct Info<'a> {
    module: &'a str,
    field: &'a str,
    flags: u32,
}

fn imports<'a>(name: &'a str) -> HashMap<(&'a str, &'a str), u32> {
    let mut imports = HashMap::new();
    {
        let entries = vec![Info { module: name, field: "f", flags: 7 }];
        imports.extend(entries.iter().map(|entry| ((entry.module, entry.field), entry.flags)));
    }
    imports
}
fn main() {
    println!("{:?}", imports("lib"));
}
