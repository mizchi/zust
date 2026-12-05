// An associated type of a type parameter whose name starts with underscores, as a derive writes it
// (serde's `fn serialize<__S>(..) -> Result<__S::Ok, __S::Error> where __S: Serializer`).
mod ser {
    pub trait Serializer: Sized {
        type Ok;
        type Error;
        type Seq<'a>
        where
            Self: 'a;
        fn serialize_i64(self, v: i64) -> Result<Self::Ok, Self::Error>;
    }
    pub trait Serialize {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer;
    }
}
struct Text<'a>(&'a mut String);
impl<'a> ser::Serializer for Text<'a> {
    type Ok = usize;
    type Error = String;
    type Seq<'b>
        = &'b [u8]
    where
        Self: 'b;
    fn serialize_i64(self, v: i64) -> Result<usize, String> {
        if v < 0 {
            return Err(format!("negative: {v}"));
        }
        self.0.push_str(&v.to_string());
        Ok(self.0.len())
    }
}
struct Point {
    x: i64,
}
const _: () = {
    use crate::ser as _ser;
    impl _ser :: Serialize for Point {
        fn serialize < __S > (& self , __serializer : __S ) -> Result < __S :: Ok , __S :: Error > where __S : _ser :: Serializer , {
            _ser :: Serializer :: serialize_i64 (__serializer , self . x )
        }
    }
};
fn first<_S: ser::Serializer>(s: _S) -> Option<_S::Ok> {
    s.serialize_i64(7).ok()
}
fn seq<'a, __S: ser::Serializer + 'a>(x: __S::Seq<'a>) -> __S::Seq<'a> {
    x
}
fn main() {
    use ser::Serialize;
    let mut s = String::new();
    println!("{:?}", Point { x: 5 }.serialize(Text(&mut s)));
    println!("{:?}", Point { x: -5 }.serialize(Text(&mut s)));
    println!("{:?}", first(Text(&mut s)));
    println!("{s} {:?}", seq::<Text>(b"ab"));
}
