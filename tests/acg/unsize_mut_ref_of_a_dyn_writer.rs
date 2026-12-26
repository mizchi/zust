// `&mut dst` of `dst: &mut dyn Write` passed as a `&mut dyn Write` (tar's `pad_zeroes(&mut dst, len)` in builder.rs):
// rustc unsizes the `&mut &mut dyn Write` (the `&mut dyn Write` is a Write) rather than reborrowing the object inside,
// which would have to live as long as `dst` itself. "`dst` does not live long enough" before.
use std::io::{self, Write};

fn append(mut dst: &mut dyn Write, header: &[u8]) -> io::Result<()> {
    dst.write_all(header)?;
    pad_zeroes(&mut dst, 3)?;
    Ok(())
}

fn append2<'a>(dst: &'a mut (dyn Write + 'a), header: &[u8]) -> io::Result<()> {
    let mut d = dst;
    d.write_all(header)?;
    pad_zeroes(&mut d, 3)?;
    Ok(())
}

fn pad_zeroes(dst: &mut dyn Write, len: u64) -> io::Result<()> {
    dst.write_all(&[0; 4][..len as usize])?;
    Ok(())
}

fn main() {
    let mut out: Vec<u8> = Vec::new();
    append(&mut out, &[9]).unwrap();
    append2(&mut out, &[8]).unwrap();
    println!("{:?}", out);
}
