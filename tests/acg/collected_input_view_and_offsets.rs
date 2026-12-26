struct Entry<'a> {
    name: &'a str,
    items: Vec<u8>,
}

fn append(buf: &mut Vec<u8>, b: u8) {
    buf.push(b);
}

fn collect(entries: &[Entry]) {
    let mut buffer = Vec::new();
    let mut rows = entries.iter().map(|entry| {
        let start = buffer.len();
        append(&mut buffer, 1);
        let offsets = entry.items.iter().map(|&item| {
            append(&mut buffer, item);
            buffer.len()
        }).collect::<Vec<_>>();
        (entry.name, start, offsets.len())
    }).collect::<Vec<_>>();
    rows.sort_by_key(|row| row.0);
    println!("{} {:?}", buffer.len(), rows);
}

fn main() {
    collect(&[Entry {name: "test", items: vec![3, 4]}]);
}
