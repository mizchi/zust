#![allow(dead_code)]
struct Meta { code: u8 }
struct Entry<'a> { meta: &'a Meta, name: Option<&'a str>, count: u8 }
struct Row<'a> { name: &'a str, code: u8 }
enum State<'a> { Full(Entry<'a>), Empty }

impl<'a> State<'a> {
    fn next(&mut self) -> Option<Row<'a>> {
        let entry = match self {
            State::Empty => return None,
            State::Full(entry) => entry,
        };
        let out = entry.name.take().map(|name| Row { name, code: entry.meta.code });
        *self = State::Empty;
        out
    }
}

fn main() {
    let mut s = State::Full(Entry { meta: &Meta { code: 3 }, name: Some("ok"), count: 4 });
    let row = s.next().unwrap();
    println!("{} {}", row.name, row.code);
}
