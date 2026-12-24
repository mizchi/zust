// `?` from a TryReserveError into an io::Error (std's `impl From<TryReserveError> for io::Error`: OutOfMemory)
use std::io;
fn grow(v: &mut Vec<u64>, extra: usize) -> io::Result<usize> {
    v.try_reserve(extra)?;
    v.push(1);
    Ok(v.len())
}
fn parse(mut each: impl FnMut(u32) -> io::Result<()>) -> io::Result<()> {
    for i in 0..3 {
        each(i)?;
    }
    Ok(())
}
fn main() {
    let mut v = vec![0u64];
    println!("{:?}", grow(&mut v, 4).map_err(|e| e.kind()));
    let e = grow(&mut v, usize::MAX).unwrap_err();
    println!("{:?} {}", e.kind(), e);
    let mut blocks: Vec<u32> = Vec::new();
    let r = parse(|x| {
        blocks.try_reserve(1)?;
        blocks.push(x * 2);
        Ok(())
    });
    println!("{:?} {:?}", r.map_err(|e| e.kind()), blocks);
}
