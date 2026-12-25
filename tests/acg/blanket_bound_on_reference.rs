// sec1 0.8.1 `src/private_key.rs:122`: `OctetStringRef::new(..)?.encoded_len()`, where der has
// `impl<T: EncodeValue + Tagged + ?Sized> Encode for T` and `impl EncodeValue for &OctetStringRef`.
pub trait EncodeValue {
    fn value_len(&self) -> u32;
}

pub trait Encode {
    fn encoded_len(&self) -> u32;
}

impl<T: EncodeValue + ?Sized> Encode for T {
    fn encoded_len(&self) -> u32 {
        self.value_len() + 2
    }
}

pub struct OctetStringRef(u8);

impl EncodeValue for &OctetStringRef {
    fn value_len(&self) -> u32 {
        self.0 as u32
    }
}

trait Marker {}
struct S;
impl Marker for &S {}

trait Tag {
    fn tag(&self) -> u32;
}

impl<T: Marker + ?Sized> Tag for T {
    fn tag(&self) -> u32 { 9 }
}

fn tag<'a>(s: &'a S) -> u32 {
    s.tag()
}

fn main() {
    let o: &OctetStringRef = &OctetStringRef(3);
    println!("{} {}", o.encoded_len(), (&o).encoded_len());
    let owned = OctetStringRef(3);
    println!("{} {}", (&owned).encoded_len(), tag(&S));
}
