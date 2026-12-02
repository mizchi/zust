pub trait ToB { type Bytes; fn to_b(&self) -> Self::Bytes; }
pub struct Big(Vec<u8>);
impl ToB for Big { type Bytes = Vec<u8>; fn to_b(&self) -> Self::Bytes { self.0.clone() } }
pub trait FromB: Sized { type Bytes: ?Sized; fn from_b(b: &Self::Bytes) -> Self; }
impl FromB for Big { type Bytes = [u8]; fn from_b(b: &Self::Bytes) -> Self { Big(b.to_vec()) } }
fn main() { let b = Big::from_b(&[1, 2][..]); println!("{:?}", b.to_b()); }
