// A trait implemented for `&mut T` only: its default methods on a reference receiver, by the path forms, through a
// generic fn, and by the autoref of a place (serde's `serializer.collect_seq(self)` with `impl Serializer for &mut
// Serializer<W, F>`)
use std::collections::BTreeSet;
use std::io;

pub trait Tr: Sized {
    fn req(self, v: u8);
    fn dflt(self, a: u8) {
        self.req(a + 1)
    }
}
pub struct Plain {
    w: Vec<u8>,
}
impl<'a> Tr for &'a mut Plain {
    fn req(self, v: u8) {
        self.w.push(v);
    }
}
fn through<T: Tr>(t: T) {
    t.dflt(40)
}
fn forms() {
    let mut p = Plain { w: vec![] };
    (&mut p).dflt(1);
    let r = &mut p;
    r.dflt(3);
    Tr::dflt(&mut p, 7);
    <&mut Plain as Tr>::dflt(&mut p, 9);
    <&mut Plain>::dflt(&mut p, 11);
    through(&mut p);
    p.req(50);
    p.dflt(60);
    println!("{:?}", p.w);
}

pub trait Serialize {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer;
}
pub trait SerializeSeq {
    type Ok;
    type Error;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error>;
    fn end(self) -> Result<Self::Ok, Self::Error>;
}
pub trait Serializer: Sized {
    type Ok;
    type Error;
    type SerializeSeq: SerializeSeq<Ok = Self::Ok, Error = Self::Error>;
    fn serialize_u8(self, v: u8) -> Result<Self::Ok, Self::Error>;
    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error>;
    fn collect_seq<I>(self, iter: I) -> Result<Self::Ok, Self::Error>
    where
        I: IntoIterator,
        <I as IntoIterator>::Item: Serialize,
    {
        let mut iter = iter.into_iter();
        let mut serializer = self.serialize_seq(None)?;
        iter.try_for_each(|item| serializer.serialize_element(&item))?;
        serializer.end()
    }
}
impl Serialize for u8 {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_u8(*self)
    }
}
impl<'a, T: ?Sized + Serialize> Serialize for &'a T {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        (**self).serialize(serializer)
    }
}
macro_rules! seq_impl {
    ($ty:ident <T>) => {
        impl<T> Serialize for $ty<T>
        where
            T: Serialize,
        {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                serializer.collect_seq(self)
            }
        }
    };
}
seq_impl!(Vec<T>);
seq_impl!(BTreeSet<T>);

#[derive(Debug)]
pub struct Error;
pub struct Ser<W> {
    writer: W,
}
pub struct Compound<'a, W: 'a> {
    ser: &'a mut Ser<W>,
    first: bool,
}
impl<'a, W: io::Write> Serializer for &'a mut Ser<W> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Compound<'a, W>;
    fn serialize_u8(self, v: u8) -> Result<(), Error> {
        self.writer.write_all(v.to_string().as_bytes()).map_err(|_| Error)
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<Compound<'a, W>, Error> {
        self.writer.write_all(b"[").map_err(|_| Error)?;
        Ok(Compound { ser: self, first: true })
    }
}
impl<'a, W: io::Write> SerializeSeq for Compound<'a, W> {
    type Ok = ();
    type Error = Error;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Error> {
        if !self.first {
            self.ser.writer.write_all(b",").map_err(|_| Error)?;
        }
        self.first = false;
        value.serialize(&mut *self.ser)
    }
    fn end(self) -> Result<(), Error> {
        self.ser.writer.write_all(b"]").map_err(|_| Error)
    }
}
struct WriterFormatter {
    out: Vec<u8>,
}
impl io::Write for WriterFormatter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.out.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
struct MethodReceiver;
impl MethodReceiver {
    fn selected(&mut self) -> u8 { 1 }
}
trait ReferenceDefault: Sized {
    fn selected(self) -> u8 { 2 }
}
impl ReferenceDefault for &MethodReceiver {}

struct Bytes([u8; 1]);
impl std::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}
trait Stream {
    fn tag() -> u8;
    fn stream_tag(&self) -> u8 {
        Self::tag()
    }
}
impl Stream for &Bytes {
    fn tag() -> u8 { 7 }
}
impl Stream for &[u8] {
    fn tag() -> u8 { 0 }
}
fn stream_tag<S: Stream>(stream: &mut S) -> u8 {
    stream.stream_tag()
}

fn main() {
    forms();
    let mut wf = WriterFormatter { out: vec![] };
    {
        let mut ser = Ser { writer: &mut wf };
        vec![1u8, 2, 3].serialize(&mut ser).unwrap();
        let s: BTreeSet<u8> = [9u8, 4].into_iter().collect();
        s.serialize(&mut ser).unwrap();
        vec![vec![5u8], vec![]].serialize(&mut ser).unwrap();
    }
    println!("{}", String::from_utf8(wf.out).unwrap());
    let mut receiver = MethodReceiver;
    println!("{} {}", (&receiver).selected(), (&mut receiver).selected());
    let bytes = Bytes([0]);
    println!("{}", stream_tag(&mut &bytes));
}
