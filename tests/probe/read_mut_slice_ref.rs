use std::io::{BufRead, BufReader, Read};

struct Custom;
impl Read for Custom {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        out[0] = 1;
        Ok(1)
    }
    fn read_exact(&mut self, out: &mut [u8]) -> std::io::Result<()> {
        out[0] = 9;
        Ok(())
    }
}

fn generic<R: Read>(mut r: R) -> u8 {
    let mut b = [0u8];
    r.read_exact(&mut b).unwrap();
    b[0]
}

fn main() {
    let data = b"hello\nworld\n";
    let mut src: &[u8] = data;
    let mut head = [0u8; 2];
    // Read through `&mut &[u8]` (std: `impl Read for &[u8]`, reached by autoref)
    (&mut src).read_exact(&mut head).unwrap();
    let mut line = String::new();
    {
        // `BufReader<&mut &[u8]>` needs `&mut &[u8]: Read` (std: `impl<R: Read + ?Sized> Read for &mut R`)
        let mut r = BufReader::new(&mut src);
        r.read_line(&mut line).unwrap();
    }
    // BufRead through `&mut &[u8]` (std: `impl BufRead for &[u8]`)
    let mut rest: &[u8] = b"a\nb\n";
    let mut first = String::new();
    (&mut rest).read_line(&mut first).unwrap();
    println!("{:?} {:?} {:?} {:?}", std::str::from_utf8(&head).unwrap(), line, first, rest);

    let mut custom = Custom;
    println!("override {}", generic(&mut &mut custom));
    let mut short: &[u8] = b"xy";
    let mut buf = [9u8; 3];
    let err = (&mut short).read_exact(&mut buf).unwrap_err();
    println!("{:?} {:?} {:?}", err.kind(), buf, short);
    let mut invalid: &[u8] = b"x\xff\nz";
    let mut text = String::from("start");
    let err = (&mut invalid).read_to_string(&mut text).unwrap_err();
    println!("{:?} {:?} {:?}", err.kind(), text, invalid);
    let err = (&mut invalid).read_line(&mut text).unwrap_err();
    println!("{:?} {:?} {:?}", err.kind(), text, invalid);
    let mut chunks = BufReader::with_capacity(1, "é\nx".as_bytes());
    println!("{} {:?}", chunks.read_line(&mut text).unwrap(), text);
}
