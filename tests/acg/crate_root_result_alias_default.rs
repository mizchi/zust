// The crate root's `type Result<T, E = Error> = core::result::Result<T, E>` (#254): its body names the prelude's enum,
// not the alias again; a use gives one argument or both
#[derive(Debug)]
pub struct Error;
pub type Result<T, E = Error> = core::result::Result<T, E>;

fn one() -> Result<u8> {
    Err(Error)
}
fn two() -> Result<u8, String> {
    Ok(7)
}

fn main() {
    println!("{:?} {:?}", one(), two());
}
