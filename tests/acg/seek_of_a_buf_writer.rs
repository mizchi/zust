// std's `impl<W: Write + Seek> Seek for BufWriter<W>` ("the trait bound `BufWriter<Cursor<Vec<u8>>>: Seek` is not
// satisfied" before; image's encoders)
use std::io::{BufWriter, Cursor, Seek, SeekFrom, Write};

fn patch<W: Write + Seek>(w: &mut W) -> std::io::Result<u64> {
    w.write_all(b"abc")?;
    w.seek(SeekFrom::Start(1))?;
    w.write_all(b"X")?;
    let at = w.stream_position()?;
    w.seek(SeekFrom::End(0))?;
    w.write_all(b"d")?;
    w.rewind()?;
    w.write_all(b"_")?;
    Ok(at)
}

fn main() {
    let mut b = BufWriter::new(Cursor::new(vec![]));
    println!("{}", patch(&mut b).unwrap());
    println!("{}", b.seek(SeekFrom::Current(2)).unwrap());
    println!("{:?}", b.into_inner().unwrap().into_inner());
}
