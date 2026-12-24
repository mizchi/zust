// `BufWriter::into_inner`'s error, `io::IntoInnerError<W>`: by its name, through `into_error` / `into_parts`, and
// into an `io::Error` by `?` (zip's `w.into_inner().map_err(|e| ZipError::Io(e.into_error()))`).
use std::io::{self, BufWriter, IntoInnerError, Write};

#[derive(Debug)]
enum ZipError {
    Io(io::Error),
}

fn finish(w: BufWriter<Vec<u8>>) -> Result<Vec<u8>, ZipError> {
    w.into_inner().map_err(|e| ZipError::Io(e.into_error()))
}

fn finish_q(w: BufWriter<Vec<u8>>) -> io::Result<Vec<u8>> {
    Ok(w.into_inner()?)
}

fn parts(r: Result<Vec<u8>, IntoInnerError<BufWriter<Vec<u8>>>>) -> usize {
    match r {
        Ok(v) => v.len(),
        Err(e) => {
            let (err, _w) = e.into_parts();
            err.kind() as usize
        }
    }
}

fn main() {
    let mut w = BufWriter::new(Vec::new());
    w.write_all(b"abc").unwrap();
    println!("{:?}", finish(w).unwrap());
    let mut w = BufWriter::new(Vec::new());
    w.write_all(b"de").unwrap();
    println!("{:?}", finish_q(w).unwrap());
    let w = BufWriter::new(vec![1u8]);
    println!("{}", parts(w.into_inner()));
    let w = BufWriter::new(vec![2u8]);
    println!("{:?}", w.into_inner().unwrap());
}
