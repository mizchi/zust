// lebe's reader traits, one blanket impl per trait argument (`impl<R: Read> ReadEndian<u16> for R` beside
// `ReadEndian<[u16]>`, ...), called on a `&[u8]` reader: `reader.read_le()` whose argument the `let`'s type gives,
// a slice or a number given to a default method, exr's `Data::read_slice_ne(read: &mut impl Read, ..)` and lebe's
// `u16::read_le_from(&mut reader)`. The `&[u8]` reader advances; the call's argument picks the impl
use std::io::{Read, Result};

pub trait ReadEndian<T: ?Sized> {
    fn read_le_into(&mut self, value: &mut T) -> Result<()>;
    fn read_native_into(&mut self, value: &mut T) -> Result<()> {
        self.read_le_into(value)
    }
    fn read_le(&mut self) -> Result<T> where T: Sized + Default {
        let mut value = T::default();
        self.read_le_into(&mut value)?;
        Ok(value)
    }
}

macro_rules! simple {
    ($type: ident) => {
        impl<R: Read> ReadEndian<$type> for R {
            fn read_le_into(&mut self, value: &mut $type) -> Result<()> {
                let mut bytes = [0u8; std::mem::size_of::<$type>()];
                self.read_exact(&mut bytes)?;
                *value = $type::from_le_bytes(bytes);
                Ok(())
            }
        }
        impl<R: Read> ReadEndian<[$type]> for R {
            fn read_le_into(&mut self, value: &mut [$type]) -> Result<()> {
                for v in value { self.read_le_into(v)?; }
                Ok(())
            }
        }
    };
}
simple!(u8);
simple!(u16);
simple!(u32);
simple!(f32);

// a reader for a reference: `Read` has an impl for references
pub struct Sevens;
impl Read for &Sevens {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        buf.fill(7);
        Ok(buf.len())
    }
}

// (lebe's: `u16::read_le_from(&mut reader)`)
pub trait ReadPrimitive<R: Read + ReadEndian<Self>>: Sized + Default {
    fn read_le_from(read: &mut R) -> Result<Self> {
        read.read_le()
    }
}
impl<R: Read + ReadEndian<P>, P: Default> ReadPrimitive<R> for P {}

pub trait Data: Sized + Default {
    fn read_slice_ne(read: &mut impl Read, slice: &mut [Self]) -> Result<()>;
}
macro_rules! data {
    ($type: ident) => {
        impl Data for $type {
            fn read_slice_ne(read: &mut impl Read, slice: &mut [Self]) -> Result<()> {
                read.read_native_into(slice)?;
                Ok(())
            }
        }
    };
}
data!(u8);
data!(u16);
data!(u32);

fn main() -> Result<()> {
    let data: Vec<u8> = (1..=40).collect();
    let mut reader: &[u8] = &data;
    let a: u16 = reader.read_le()?;
    let b: u32 = reader.read_le()?;
    let mut c = [0u16; 3];
    reader.read_native_into(&mut c[..])?;
    let mut d = 0u8;
    reader.read_native_into(&mut d)?;
    let e: f32 = reader.read_le()?;
    println!("{a} {b} {c:?} {d} {e}");
    let mut g = [0u8; 2];
    (&Sevens).read(&mut g)?;
    println!("{g:?}");
    let mut h = [0u16; 2];
    let mut rest: &[u8] = &data[30..];
    u16::read_slice_ne(&mut rest, &mut h)?;
    let mut i = [0u8; 3];
    u8::read_slice_ne(&mut std::io::Cursor::new(&data[..3]), &mut i)?;
    println!("{h:?} {i:?}");
    let mut rest: &[u8] = &data[10..];
    let j = u16::read_le_from(&mut rest)?;
    let k = u32::read_le_from(&mut rest)?;
    println!("{j} {k}");
    Ok(())
}
