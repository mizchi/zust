use std::error::Error;

#[derive(Debug)]
struct LocalError(u32);
impl std::fmt::Display for LocalError {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(fmt, "{}", self.0)
    }
}
impl Error for LocalError {}

fn boxed(result: Result<u32, LocalError>) -> Result<u32, Box<dyn Error>> {
    result.map_err(Box::from)
}
fn scalar(result: Result<u8, u16>) -> Result<u8, Box<u16>> {
    result.map_err(Box::from)
}
fn main() {
    println!("{} {} {}", boxed(Ok(7)).unwrap(), boxed(Err(LocalError(17))).unwrap_err(), *scalar(Err(32)).unwrap_err());
}
