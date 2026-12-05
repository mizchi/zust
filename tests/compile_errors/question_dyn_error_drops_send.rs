// `?` from a `Box<dyn Error + Send + Sync>` into a `Box<dyn Error>`: std's `From<E: Error>` needs a sized error, and
// the object is none (rustc: "`?` couldn't convert the error", E0277)
use std::error::Error;
fn step() -> Result<u32, Box<dyn Error + Send + Sync>> {
    Err("no".into())
}
fn all() -> Result<u32, Box<dyn Error>> {
    let v = step()?;
    Ok(v)
}
fn main() {
    let _ = all();
}
