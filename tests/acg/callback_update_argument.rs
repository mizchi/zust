use std::sync::Arc;
struct Dwarf<'a> {
    bytes: &'a [u8],
}
struct Load<'a> {
    parent: Dwarf<'a>,
}
impl<'a> Dwarf<'a> {
    fn update(&mut self, other: &Dwarf<'a>) {
        self.bytes = other.bytes
    }
}
fn load<'a>(source: Load<'a>, d: Dwarf<'a>) -> Option<Arc<Dwarf<'a>>> {
    Some(d).map(|mut item| {
        item.update(&source.parent);
        Arc::new(item)
    })
}
fn main() {
    let x = load(
        Load {
            parent: Dwarf { bytes: b"A" },
        },
        Dwarf { bytes: b"B" },
    )
    .unwrap();
    println!("{}", x.bytes[0]);
}
