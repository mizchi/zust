enum Addr<'a> {
    Name(&'a str),
    Pos(u32),
}
struct Key<'a> {
    name: &'a str,
    kind: u8,
}
struct Entry<'a> {
    key: Key<'a>,
}
fn append(buf: &mut Vec<u8>, value: u8) {
    buf.push(value);
}
fn table(entries: &[Entry]) {
    let mut buffer = Vec::new();
    let symbols = entries
        .iter()
        .filter_map(|e| {
            let start = buffer.len();
            append(&mut buffer, 1);
            let addr = match e.key.kind {
                1 => Addr::Name(e.key.name),
                2 => Addr::Pos(2),
                _ => return None,
            };
            Some((e.key.name, start, addr))
        })
        .collect::<Vec<_>>();
    println!("{} {}", buffer.len(), symbols.len());
}
fn main() {
    table(&[Entry {
        key: Key { name: "x", kind: 1 },
    }]);
}
