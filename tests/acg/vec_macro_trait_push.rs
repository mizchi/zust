struct Byte(u8);

trait PushByte {
    fn push(&mut self, value: Byte);
}

impl PushByte for Vec<u8> {
    fn push(&mut self, value: Byte) {
        self.extend_from_slice(&[value.0]);
    }
}

fn main() {
    let mut bytes = vec![1u8, 2];
    <Vec<u8> as PushByte>::push(&mut bytes, Byte(3));
    println!("{bytes:?}");
}
