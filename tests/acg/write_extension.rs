use std::io::Write;
trait ByteOrder {
    fn write_u16(buf: &mut [u8], n: u16);
}
enum BigEndian {}
impl ByteOrder for BigEndian {
    fn write_u16(buf: &mut [u8], n: u16) {
        buf[0] = (n >> 8) as u8;
        buf[1] = n as u8;
    }
}
trait WriteBytesExt: Write {
    fn write_u16<T: ByteOrder>(&mut self, n: u16) -> std::io::Result<()> {
        let mut b = [0; 2];
        T::write_u16(&mut b, n);
        self.write_all(&b)
    }
}
impl<W: Write + ?Sized> WriteBytesExt for W {}
fn main() {
    let mut v = vec![];
    v.write_u16::<BigEndian>(517).unwrap();
    println!("{:?}", v);
}
