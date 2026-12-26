enum Address<'a> {
    Global(&'a str),
    Function(u32),
}
struct Key<'a> {
    name: &'a str,
    ty: u8,
}
struct Export<'a> {
    key: Key<'a>,
}
struct Meta<'a> {
    exports: Vec<Export<'a>>,
    name: &'a str,
}
fn write_bytes_padded(buffer: &mut Vec<u8>, bytes: &[u8]) {
    buffer.extend(bytes);
}
fn get_and_increment(n: &mut u32) -> u32 {
    let v = *n;
    *n += 1;
    v
}
fn table(metadata: &[Meta]) {
    let mut buffer = Vec::new();
    let mut function_count = 0;
    let libraries = metadata
        .iter()
        .map(|metadata| {
            let name_address = u32::try_from(buffer.len()).unwrap();
            write_bytes_padded(&mut buffer, metadata.name.as_bytes());
            let mut symbols = metadata
                .exports
                .iter()
                .filter_map(|export| {
                    let name_address = u32::try_from(buffer.len()).unwrap();
                    write_bytes_padded(&mut buffer, export.key.name.as_bytes());
                    let address = match &export.key.ty {
                        1 => Address::Global(export.key.name),
                        2 => Address::Function(get_and_increment(&mut function_count)),
                        _ => return None,
                    };
                    Some((export.key.name, name_address, address))
                })
                .collect::<Vec<_>>();
            symbols.sort_by_key(|(name, ..)| *name);
            let start = buffer.len();
            for (name, _, _) in symbols {
                write_bytes_padded(&mut buffer, name.as_bytes());
            }
            (metadata.name, name_address, start)
        })
        .collect::<Vec<_>>();
    println!("{} {:?}", buffer.len(), libraries);
}
fn main() {
    table(&[Meta {
        name: "abc",
        exports: vec![Export {
            key: Key { name: "x", ty: 1 },
        }],
    }]);
}
