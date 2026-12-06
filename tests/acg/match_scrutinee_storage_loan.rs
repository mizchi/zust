use std::io::{self, BufRead, ErrorKind};

fn copy_line<R: BufRead + ?Sized>(r: &mut R, out: &mut Vec<u8>) -> io::Result<usize> {
    loop {
        let available = match r.fill_buf() {
            Ok(buf) => buf,
            Err(ref err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        out.extend_from_slice(available);
        let used = available.len();
        r.consume(used);
        return Ok(used);
    }
}

fn main() {
    let mut input = &b"abc"[..];
    let mut output = Vec::new();
    let count = copy_line(&mut input, &mut output).unwrap();
    println!("{count} {output:?} {}", input.len());
}
