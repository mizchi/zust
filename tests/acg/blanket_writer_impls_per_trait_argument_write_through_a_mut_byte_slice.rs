// lebe's writer traits, one blanket impl per trait argument (`impl<W: Write> WriteEndian<u16> for W` beside
// `WriteEndian<[u16]>`, ...), called on a `&mut [u8]` writer, by value or through `&mut dst`, on each of
// `chunks_mut`'s chunks, through a default method and through `&mut impl Write`. The writer is the reference,
// which advances over the bytes: the bytes themselves are not a writer
use std::io::{Result, Write};

pub trait WriteEndian<T: ?Sized> {
    fn write_le(&mut self, value: &T) -> Result<()>;
    fn write_ne(&mut self, value: &T) -> Result<()> {
        self.write_le(value)
    }
}

macro_rules! simple {
    ($type: ident) => {
        impl<W: Write> WriteEndian<$type> for W {
            fn write_le(&mut self, value: &$type) -> Result<()> {
                self.write_all(&value.to_le_bytes())
            }
        }
        impl<W: Write> WriteEndian<[$type]> for W {
            fn write_le(&mut self, value: &[$type]) -> Result<()> {
                for v in value {
                    self.write_le(v)?;
                }
                Ok(())
            }
        }
    };
}
simple!(u8);
simple!(u16);
simple!(u32);
simple!(f32);

fn put(write: &mut impl Write, slice: &[u16]) -> Result<()> {
    write.write_ne(slice)
}

fn main() -> Result<()> {
    let mut buf = [0u8; 16];
    let mut dst: &mut [u8] = &mut buf;
    dst.write_le(&0x0102u16)?;
    dst.write_le(&[0x0304u16, 0x0506][..])?;
    (&mut dst).write_le(&7u8)?;
    (&mut dst).write_ne(&[8u8, 9][..])?;
    dst.write_le(&1.5f32)?;
    put(&mut dst, &[0x0a0b])?;
    println!("{buf:?}");
    let mut tmp = vec![0u8; 6];
    for (i, mut out) in tmp.chunks_mut(2).enumerate() {
        out.write_le(&(0x1110u16 + i as u16))?;
    }
    println!("{tmp:?}");
    let mut v: Vec<u8> = Vec::new();
    v.write_le(&[0x0d0c0b0au32][..])?;
    put(&mut v, &[1, 2])?;
    println!("{v:?}");
    Ok(())
}
