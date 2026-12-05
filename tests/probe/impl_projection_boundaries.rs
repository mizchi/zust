#![allow(dead_code)]

trait Select<U> { type Value; }
struct Source;
impl Select<[u8; 1]> for Source { type Value = u32; }

impl Select<[u8; 2]> for Source
where
    <Self as Select<[u8; 1]>>::Value: Copy,
{
    type Value = i32;
}

trait Given { type Value; }
struct Wrapper<T>(T);
impl<T> Given for Wrapper<T>
where
    Self: Given<Value = T>,
    Self::Value: Copy,
{
    type Value = T;
}

fn main() {
    let value: <Source as Select<[u8; 2]>>::Value = -1;
    assert_eq!(value, -1);
}
