use std::cmp::Reverse;
use std::fmt::{self, Display};
use std::marker::PhantomData;
use std::num::Wrapping;
use std::ops::{Range, RangeFrom};

macro_rules! tri {
    ($expr:expr) => {
        match $expr {
            Ok(val) => val,
            Err(err) => return Err(err),
        }
    };
}

pub trait Error: Sized {
    fn custom(m: &str) -> Self;
}
impl Error for String {
    fn custom(m: &str) -> String {
        m.to_string()
    }
}

pub trait Visitor<'de>: Sized {
    type Value;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result;
    fn visit_u32<E: Error>(self, v: u32) -> Result<Self::Value, E> {
        let _ = v;
        Err(E::custom("u32"))
    }
}

pub trait DeserializeSeed<'de>: Sized {
    type Value;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error>;
}
impl<'de, T: Deserialize<'de>> DeserializeSeed<'de> for PhantomData<T> {
    type Value = T;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<T, D::Error> {
        T::deserialize(d)
    }
}

pub trait Deserializer<'de>: Sized {
    type Error: Error;
    fn get(self) -> Result<u32, Self::Error>;
    fn deserialize_struct<V>(self, name: &'static str, fields: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>;
}

pub struct U32Deserializer(pub u32);
impl<'de> Deserializer<'de> for U32Deserializer {
    type Error = String;
    fn get(self) -> Result<u32, String> {
        Ok(self.0)
    }
    fn deserialize_struct<V>(self, _name: &'static str, _fields: &'static [&'static str], visitor: V) -> Result<V::Value, String>
    where
        V: Visitor<'de>,
    {
        visitor.visit_u32(self.0)
    }
}

pub trait Deserialize<'de>: Sized {
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>;
}

impl<'de> Deserialize<'de> for u32 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        d.get()
    }
}
impl<'de> Deserialize<'de> for bool {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
        d.get().map(|x| x != 0)
    }
}

// (a closure in a method of an impl with `'de`: the fn's bounds, which the closure does not list as its own)
impl<'de, T> Deserialize<'de> for Wrapping<T>
where
    T: Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer).map(Wrapping)
    }
}
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Reverse<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Deserialize::deserialize(deserializer).map(|x| Reverse(x))
    }
}

pub trait DeserializeOwned: for<'de> Deserialize<'de> {}
impl<T> DeserializeOwned for T where T: for<'de> Deserialize<'de> {}

// (`V::Value` of a method's own generic: `(Idx, Idx)`, not `((), ())`)
mod range {
    use super::*;
    pub const FIELDS: &[&str] = &["start", "end"];
    pub struct RangeVisitor<Idx> {
        pub expecting: &'static str,
        pub phantom: PhantomData<Idx>,
    }
    impl<'de, Idx> Visitor<'de> for RangeVisitor<Idx>
    where
        Idx: Deserialize<'de>,
    {
        type Value = (Idx, Idx);
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str(self.expecting)
        }
    }
}
impl<'de, Idx> Deserialize<'de> for Range<Idx>
where
    Idx: Deserialize<'de>,
{
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let (start, end) = tri!(d.deserialize_struct(
            "Range",
            range::FIELDS,
            range::RangeVisitor {
                expecting: "struct Range",
                phantom: PhantomData,
            },
        ));
        Ok(start..end)
    }
}

mod range_from {
    use super::*;
    pub const FIELDS: &[&str] = &["start"];
    pub struct RangeFromVisitor<Idx> {
        pub expecting: &'static str,
        pub phantom: PhantomData<Idx>,
    }
    impl<'de, Idx> Visitor<'de> for RangeFromVisitor<Idx>
    where
        Idx: Deserialize<'de>,
    {
        type Value = Idx;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str(self.expecting)
        }
    }
}
impl<'de, Idx> Deserialize<'de> for RangeFrom<Idx>
where
    Idx: Deserialize<'de>,
{
    fn deserialize<D>(d: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let start = tri!(d.deserialize_struct(
            "RangeFrom",
            range_from::FIELDS,
            range_from::RangeFromVisitor {
                expecting: "struct RangeFrom",
                phantom: PhantomData,
            },
        ));
        Ok(start..)
    }
}

// (a trait path call through the object, in a crate whose names its prefix starts: `serde_shapes__Expected`)
pub trait Expected {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result;
}
impl<'de, T> Expected for T
where
    T: Visitor<'de>,
{
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        self.expecting(formatter)
    }
}
impl Expected for &str {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(self)
    }
}
impl Display for dyn Expected + '_ {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        Expected::fmt(self, formatter)
    }
}
pub fn invalid(exp: &dyn Expected) -> String {
    format!("invalid value, expected {}", exp)
}
