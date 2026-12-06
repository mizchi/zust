#[repr(transparent)]
struct Payload([u16; 3]);

#[derive(Clone, Copy)]
enum Tag { A, B, C }

impl Tag {
    const ALL: [Self; 3] = [Self::A, Self::B, Self::C];
}

struct TagTable(Option<[u8; Tag::ALL.len()]>);

trait Decode {
    fn decode(bytes: &[u8]) -> usize;
}

impl Decode for Payload {
    fn decode(bytes: &[u8]) -> usize {
        let mut payload = [0u8; size_of::<Self>()];
        let length = payload.len();
        payload.copy_from_slice(&bytes[..length]);
        let extended: [u8; size_of::<Self>() + align_of::<Self>()] = [0; 8];
        let label = [0u8; size_of::<Self>() + "Self".len()];
        usize::from(payload[5]) + extended.len() + label.len()
    }
}

fn main() {
    println!("{}", Payload::decode(&[1, 2, 3, 4, 5, 13]));
    let table = TagTable(Some([8, 13, 21]));
    println!("{} {}", table.0.unwrap()[2], Tag::ALL.len());
}
