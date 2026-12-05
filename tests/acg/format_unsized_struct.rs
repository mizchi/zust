use std::fmt;

struct Packet<T: ?Sized> {
    kind: u8,
    data: T,
}

impl fmt::Display for Packet<[u8]> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind, self.data.len())
    }
}

impl fmt::Debug for Packet<[u8]> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Packet({})", self)
    }
}

fn main() {
    let packet = Packet {
        kind: 7,
        data: [1u8, 2, 3],
    };
    let borrowed: &Packet<[u8]> = &packet;
    let owned: Box<Packet<[u8]>> = Box::new(Packet {
        kind: 8,
        data: [4u8, 5],
    });
    println!("{borrowed} {borrowed:?}");
    println!("{owned} {owned:?}");
}
