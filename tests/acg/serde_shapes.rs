//! Shapes of serde / serde_json code a domain model written out as JSON goes through (a serde_derive struct read from
//! and written to JSON by serde_json under zago): unit struct path patterns (`Err(fmt::Error)`), std's reflexive
//! `From`, a trait fn passed by value whose Self a where clause gives, `Tr::m(&mut x)` beside a blanket impl for
//! `&mut T`, a method its associated type's bounds choose (`map.end()` of `S::SerializeMap`), and the borrows of
//! `T::deserialize(&mut de)` then `de.end()`
macro_rules! tri { ($e:expr $(,)?) => { match $e { core::result::Result::Ok(val) => val, core::result::Result::Err(err) => return core::result::Result::Err(err) } }; }

mod p1 {
    #![allow(dead_code, unused)]
    use std::fmt;
    mod m { #[derive(Debug, PartialEq)] pub struct U; }
    fn f(b: bool) -> Result<(), fmt::Error> { if b { Ok(()) } else { Err(fmt::Error) } }
    fn g() -> Result<(), m::U> { Err(m::U) }
    pub fn main() {
        match f(false) { Ok(()) => println!("ok"), Err(fmt::Error) => println!("fmt err") }
        match g() { Ok(()) => println!("ok"), Err(m::U) => println!("m::U") }
        let u = m::U;
        match u { m::U => println!("bare") }
        match f(true) { Ok(()) => println!("ok"), Err(std::fmt::Error) => println!("x") }
    }
}

mod r1 {
    #![allow(dead_code, unused)]
    trait Read<'de> { fn next(&mut self) -> Option<&'de str>; }
    struct StrRead<'a> { s: Option<&'a str> }
    impl<'a> Read<'a> for StrRead<'a> { fn next(&mut self) -> Option<&'a str> { self.s.take() } }

    trait Deserializer<'de> { type Error; fn take(self) -> Result<&'de str, Self::Error>; }
    trait Deserialize<'de>: Sized { fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error>; }

    struct De<R> { r: R }
    impl<R> De<R> { fn end(&mut self) -> Result<(), String> { Ok(()) } }
    impl<'de, 'a, R: Read<'de>> Deserializer<'de> for &'a mut De<R> {
        type Error = String;
        fn take(self) -> Result<&'de str, String> { self.r.next().ok_or_else(|| "eof".to_string()) }
    }

    #[derive(Debug)]
    struct W<'a> { s: &'a str }
    impl<'de: 'a, 'a> Deserialize<'de> for W<'a> {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> { Ok(W { s: d.take()? }) }
    }

    fn from_trait<'de, R: Read<'de>, T: Deserialize<'de>>(read: R) -> Result<T, String> {
        let mut de = De { r: read };
        let value = T::deserialize(&mut de)?;
        de.end()?;
        Ok(value)
    }

    fn from_str<'a, T: Deserialize<'a>>(s: &'a str) -> Result<T, String> { from_trait(StrRead { s: Some(s) }) }

    pub fn main() {
        let raw = String::from("hello");
        let w: W = from_str(&raw).unwrap();
        println!("{w:?}");
    }
}

mod r4 {
    #![allow(dead_code, unused)]
    struct De { n: u32 }
    impl De { fn end(&mut self) -> u32 { self.n } }
    #[derive(Debug)]
    struct W<'a> { s: &'a str }
    fn make<'x, D>(_d: D) -> W<'x> { W { s: "k" } }
    pub fn main() {
        let mut de = De { n: 1 };
        let v = make(&mut de);
        de.end();
        println!("{:?}", v);
    }
}

mod r7 {
    #![allow(dead_code, unused)]
    trait Read<'de> { fn next(&mut self) -> Option<&'de str>; }
    struct StrRead<'a> { s: Option<&'a str> }
    impl<'a> Read<'a> for StrRead<'a> { fn next(&mut self) -> Option<&'a str> { self.s.take() } }

    trait Deserializer<'de> { type Error; fn take(self) -> Result<&'de str, Self::Error>; }
    trait Deserialize<'de>: Sized { fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error>; }

    struct De<R> { r: R }
    impl<R> De<R> { fn end(&mut self) -> Result<(), String> { Ok(()) } }
    impl<'de, 'a, R: Read<'de>> Deserializer<'de> for &'a mut De<R> {
        type Error = String;
        fn take(self) -> Result<&'de str, String> { self.r.next().ok_or_else(|| "eof".to_string()) }
    }

    #[derive(Debug)]
    struct W<'a> { s: &'a str }
    impl<'de: 'a, 'a> Deserialize<'de> for W<'a> {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> { Ok(W { s: d.take()? }) }
    }

    fn from_trait<'de, R: Read<'de>, T: Deserialize<'de>>(read: R) -> Result<T, String> {
        let mut de = De { r: read };
        let value: T = Deserialize::deserialize(&mut de)?;
        de.end()?;
        Ok(value)
    }

    fn from_str<'a, T: Deserialize<'a>>(s: &'a str) -> Result<T, String> { from_trait(StrRead { s: Some(s) }) }

    pub fn main() {
        let raw = String::from("hello");
        let w: W = from_str(&raw).unwrap();
        println!("{w:?}");
    }
}

mod f1 {
    #![allow(dead_code, unused)]
    use std::borrow::Cow;
    fn conv<'a, R: From<Cow<'a, str>>>(c: Cow<'a, str>) -> R { Some(c).map(From::from).unwrap() }
    fn conv2<'a, R: From<Cow<'a, str>>>(c: Cow<'a, str>) -> R { R::from(c) }
    fn id<'a, V: From<&'a str>>(s: &'a str) -> V { V::from(s) }
    pub fn main() {
        let r: Cow<str> = conv(Cow::Borrowed("x"));
        let r2: Cow<str> = conv2(Cow::Borrowed("y"));
        let s: String = conv(Cow::Borrowed("z"));
        let t: &str = id("w");
        let u: String = id("v");
        println!("{r} {r2} {s} {t} {u}");
    }
}

mod f2 {
    #![allow(dead_code, unused)]
    use std::borrow::Cow;
    fn conv2<'a, R: From<Cow<'a, str>>>(c: Cow<'a, str>) -> R { R::from(c) }
    pub fn main() {
        let r2: Cow<str> = conv2(Cow::Borrowed("y"));
        let c: Cow<str> = Cow::from(r2.clone());
        println!("{r2} {c}");
    }
}

mod c1 {
    #![allow(dead_code, unused)]
    use std::fmt::Display;
    mod de { pub trait Error: Sized { fn custom<T: std::fmt::Display>(t: T) -> Self; } }
    #[derive(Debug)] struct MyErr(String);
    impl de::Error for MyErr { fn custom<T: Display>(t: T) -> Self { MyErr(t.to_string()) } }
    fn f<X: de::Error>(s: &str) -> Result<i64, X> { s.parse::<i64>().map_err(de::Error::custom) }
    fn g<X: de::Error>(s: &str) -> Result<i64, X> { let w: i64 = s.parse().map_err(de::Error::custom)?; Ok(w) }
    pub fn main() { println!("{:?} {:?} {:?}", f::<MyErr>("12"), f::<MyErr>("x"), g::<MyErr>("y")); }
}

mod c2 {
    #![allow(dead_code, unused)]
    use std::fmt::Display;
    mod de {
        pub trait Error: Sized { fn custom<T: std::fmt::Display>(t: T) -> Self; }
        pub trait Deserializer { type Error: Error; fn text(self) -> Result<String, Self::Error>; }
    }
    #[derive(Debug)] struct MyErr(String);
    impl de::Error for MyErr { fn custom<T: Display>(t: T) -> Self { MyErr(t.to_string()) } }
    struct D(&'static str);
    impl de::Deserializer for D { type Error = MyErr; fn text(self) -> Result<String, MyErr> { Ok(self.0.to_string()) } }
    fn money<X: de::Deserializer>(d: X) -> Result<i64, X::Error> {
        let s = d.text()?;
        let w: i64 = s.parse().map_err(de::Error::custom)?;
        Ok(w)
    }
    pub fn main() { println!("{:?} {:?}", money(D("12")), money(D("x"))); }
}

mod m1 {
    #![allow(dead_code, unused)]
    trait MA<'de> {
        type Error;
        fn next_key<K: From<&'de str>>(&mut self) -> Result<Option<K>, Self::Error>;
        fn next_value<V: From<&'de str>>(&mut self) -> Result<V, Self::Error>;
    }
    struct M<'de>(&'de str, u8);
    impl<'de> MA<'de> for M<'de> {
        type Error = ();
        fn next_key<K: From<&'de str>>(&mut self) -> Result<Option<K>, ()> { if self.1 >= 2 { Ok(None) } else { self.1 += 1; Ok(Some(K::from(self.0))) } }
        fn next_value<V: From<&'de str>>(&mut self) -> Result<V, ()> { Ok(V::from(self.0)) }
    }
    enum Field<'de> { Other(&'de str) }
    impl<'de> From<&'de str> for Field<'de> { fn from(s: &'de str) -> Self { Field::Other(s) } }
    fn visit<'de, A: MA<'de>>(mut map: A) -> Result<usize, A::Error> {
        let mut n = 0;
        while let Some(key) = MA::next_key::<Field<'de>>(&mut map)? {
            match key { Field::Other(s) => { let Field::Other(v) = MA::next_value::<Field<'de>>(&mut map)?; n += s.len() + v.len(); } }
        }
        Ok(n)
    }
    pub fn main() { println!("{:?}", visit(M("ab", 0))); }
}

mod m6 {
    #![allow(dead_code, unused)]
    use std::marker::PhantomData;
    type Res<T> = std::result::Result<T, ()>;
    trait Read<'de> { fn get(&self) -> &'de str; }
    struct StrRead<'de>(&'de str);
    impl<'de> Read<'de> for StrRead<'de> { fn get(&self) -> &'de str { self.0 } }
    trait Seed<'de> { type Value; fn make(self, s: &'de str) -> Self::Value; }
    trait MA<'de> {
        type Error;
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error>;
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>;
    }
    struct De<R> { r: R, n: u8 }
    struct M<'a, R: 'a> { de: &'a mut De<R> }
    impl<'de, 'a, R: Read<'de> + 'a> MA<'de> for M<'a, R> {
        type Error = ();
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Res<V::Value> { Ok(seed.make(self.de.r.get())) }
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Res<Option<K::Value>> { self.de.n += 1; Ok(if self.de.n < 3 { Some(seed.make(self.de.r.get())) } else { None }) }
    }
    struct CV<'de> { value: PhantomData<&'de str> }
    impl<'de> Seed<'de> for CV<'de> { type Value = &'de str; fn make(self, s: &'de str) -> &'de str { s } }
    struct KV { tag: &'static str }
    impl<'de> Seed<'de> for KV { type Value = bool; fn make(self, s: &'de str) -> bool { s == self.tag } }
    fn visit<'de, A: MA<'de>>(mut map: A) -> Result<String, A::Error> {
        let content = MA::next_value_seed(&mut map, CV { value: PhantomData })?;
        let k = MA::next_key_seed(&mut map, KV { tag: "abc" })?;
        Ok(format!("{content:?} {k:?}"))
    }
    pub fn main() { let mut de = De { r: StrRead("abc"), n: 0 }; println!("{:?}", visit(M { de: &mut de })); }
    impl<'a, 'de, T: ?Sized> MA<'de> for &'a mut T where T: MA<'de> {
        type Error = T::Error;
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Result<V::Value, T::Error> { (**self).next_value_seed(seed) }
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, T::Error> { (**self).next_key_seed(seed) }
    }
}

mod m8 {
    #![allow(dead_code, unused)]
    use std::marker::PhantomData;
    type Res<T> = std::result::Result<T, ()>;
    trait Read<'de> { fn get(&self) -> &'de str; }
    struct StrRead<'de>(&'de str);
    impl<'de> Read<'de> for StrRead<'de> { fn get(&self) -> &'de str { self.0 } }
    trait Seed<'de> { type Value; fn make(self, s: &'de str) -> Self::Value; }
    trait MA<'de> {
        type Error;
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error>;
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>;
    }
    struct De<R> { r: R, n: u8 }
    struct M<'a, R: 'a> { de: &'a mut De<R> }
    impl<'de, 'a, R: Read<'de> + 'a> MA<'de> for M<'a, R> {
        type Error = ();
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Res<V::Value> { Ok(seed.make(self.de.r.get())) }
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Res<Option<K::Value>> { self.de.n += 1; Ok(if self.de.n < 3 { Some(seed.make(self.de.r.get())) } else { None }) }
    }
    struct CV<'de> { value: PhantomData<&'de str> }
    impl<'de> Seed<'de> for CV<'de> { type Value = &'de str; fn make(self, s: &'de str) -> &'de str { s } }
    struct KV { tag: &'static str }
    impl<'de> Seed<'de> for KV { type Value = bool; fn make(self, s: &'de str) -> bool { s == self.tag } }
    fn visit<'de, A: MA<'de>>(mut map: A) -> Result<String, A::Error> {
        let content = MA::next_value_seed(&mut map, CV { value: PhantomData })?;
        let k = MA::next_key_seed(&mut map, KV { tag: "abc" })?;
        Ok(format!("{content:?} {k:?}"))
    }
    struct M2 { v: Option<String>, n: u8 }
    impl<'de> MA<'de> for M2 {
        type Error = ();
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Res<V::Value> { let s: &'static str = Box::leak(self.v.take().unwrap_or_default().into_boxed_str()); Ok(seed.make(s)) }
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Res<Option<K::Value>> { self.n += 1; Ok(if self.n < 3 { Some(seed.make("abc")) } else { None }) }
    }
    pub fn main() { let mut de = De { r: StrRead("abc"), n: 0 }; println!("{:?}", visit(M { de: &mut de })); println!("{:?}", visit(M2 { v: Some("xy".into()), n: 0 })); let mut m2 = M2 { v: Some("zz".into()), n: 0 }; println!("{:?}", visit(&mut m2)); }
    impl<'a, 'de, T: ?Sized> MA<'de> for &'a mut T where T: MA<'de> {
        type Error = T::Error;
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Result<V::Value, T::Error> { (**self).next_value_seed(seed) }
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, T::Error> { (**self).next_key_seed(seed) }
    }
}

mod m9 {
    #![allow(dead_code, unused)]
    use std::marker::PhantomData;
    type Res<T> = std::result::Result<T, ()>;
    trait Read<'de> { fn get(&self) -> &'de str; }
    struct StrRead<'de>(&'de str);
    impl<'de> Read<'de> for StrRead<'de> { fn get(&self) -> &'de str { self.0 } }
    trait Seed<'de> { type Value; fn make(self, s: &'de str) -> Self::Value; }
    trait MA<'de> {
        type Error;
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error>;
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error>;
    }
    struct De<R> { r: R, n: u8 }
    struct M<'a, R: 'a> { de: &'a mut De<R> }
    impl<'de, 'a, R: Read<'de> + 'a> MA<'de> for M<'a, R> {
        type Error = ();
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Res<V::Value> { Ok(seed.make(self.de.r.get())) }
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Res<Option<K::Value>> { self.de.n += 1; Ok(if self.de.n < 3 { Some(seed.make(self.de.r.get())) } else { None }) }
    }
    struct CV<'de> { value: PhantomData<&'de str> }
    impl<'de> Seed<'de> for CV<'de> { type Value = &'de str; fn make(self, s: &'de str) -> &'de str { s } }
    struct KV { tag: &'static str }
    impl<'de> Seed<'de> for KV { type Value = bool; fn make(self, s: &'de str) -> bool { s == self.tag } }
    fn visit<'de, A: MA<'de>>(mut map: A) -> Result<String, A::Error> {
        let content = MA::next_value_seed(&mut map, CV { value: PhantomData })?;
        let k = MA::next_key_seed(&mut map, KV { tag: "abc" })?;
        Ok(format!("{content:?} {k:?}"))
    }
    struct M2 { v: Option<String>, n: u8 }
    impl<'de> MA<'de> for M2 {
        type Error = ();
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Res<V::Value> { let s: &'static str = Box::leak(self.v.take().unwrap_or_default().into_boxed_str()); Ok(seed.make(s)) }
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Res<Option<K::Value>> { self.n += 1; Ok(if self.n < 3 { Some(seed.make("abc")) } else { None }) }
    }
    pub fn main() { let mut de = De { r: StrRead("abc"), n: 0 }; println!("{:?}", visit(M { de: &mut de })); println!("{:?}", visit(M2 { v: Some("xy".into()), n: 0 })); let mut m2 = M2 { v: Some("zz".into()), n: 0 }; println!("{:?}", visit(&mut m2)); }
    impl<'de, T> MA<'de> for &mut T where T: ?Sized + MA<'de> {
        type Error = T::Error;
        fn next_value_seed<V: Seed<'de>>(&mut self, seed: V) -> Result<V::Value, Self::Error> { (**self).next_value_seed(seed) }
        fn next_key_seed<K: Seed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Self::Error> { (**self).next_key_seed(seed) }
    }
}

mod t1 {
    #![allow(dead_code, unused)]
    mod ser {
        pub trait SerializeSeq { type Ok; fn end(self) -> Self::Ok; }
        pub trait SerializeMap { type Ok; fn end(self) -> Self::Ok; }
        pub trait Serializer { type Ok; type SerializeSeq: SerializeSeq<Ok = Self::Ok>; type SerializeMap: SerializeMap<Ok = Self::Ok>;
            fn serialize_seq(self) -> Self::SerializeSeq; fn serialize_map(self) -> Self::SerializeMap; }
    }
    use ser::Serializer;
    struct Compound;
    impl ser::SerializeSeq for Compound { type Ok = &'static str; fn end(self) -> &'static str { "]" } }
    impl ser::SerializeMap for Compound { type Ok = &'static str; fn end(self) -> &'static str { "}" } }
    struct S;
    impl Serializer for S { type Ok = &'static str; type SerializeSeq = Compound; type SerializeMap = Compound;
        fn serialize_seq(self) -> Compound { Compound } fn serialize_map(self) -> Compound { Compound } }
    fn obj<T: Serializer>(s: T) -> T::Ok { use ser::SerializeMap; let m = s.serialize_map(); m.end() }
    fn arr<T: Serializer>(s: T) -> T::Ok { use ser::SerializeSeq; let m = s.serialize_seq(); m.end() }
    pub fn main() { println!("{} {}", obj(S), arr(S)); }
}

mod t2 {
    #![allow(dead_code, unused)]
    mod ser {
        pub trait SerializeSeq { type Ok; type Error; fn end(self) -> Result<Self::Ok, Self::Error>; }
        pub trait SerializeMap { type Ok; type Error; fn end(self) -> Result<Self::Ok, Self::Error>; }
        pub trait Serializer: Sized { type Ok; type Error; type SerializeSeq: SerializeSeq<Ok = Self::Ok, Error = Self::Error>; type SerializeMap: SerializeMap<Ok = Self::Ok, Error = Self::Error>;
            fn serialize_seq(self, n: Option<usize>) -> Result<Self::SerializeSeq, Self::Error>; fn serialize_map(self, n: Option<usize>) -> Result<Self::SerializeMap, Self::Error>; }
    }
    use ser::Serializer;
    struct Compound<'a> { out: &'a mut String }
    impl<'a> ser::SerializeSeq for Compound<'a> { type Ok = (); type Error = (); fn end(self) -> Result<(), ()> { self.out.push(']'); Ok(()) } }
    impl<'a> ser::SerializeMap for Compound<'a> { type Ok = (); type Error = (); fn end(self) -> Result<(), ()> { self.out.push('}'); Ok(()) } }
    struct S { out: String }
    impl<'a> Serializer for &'a mut S { type Ok = (); type Error = (); type SerializeSeq = Compound<'a>; type SerializeMap = Compound<'a>;
        fn serialize_seq(self, _: Option<usize>) -> Result<Compound<'a>, ()> { Ok(Compound { out: &mut self.out }) }
        fn serialize_map(self, _: Option<usize>) -> Result<Compound<'a>, ()> { Ok(Compound { out: &mut self.out }) } }
    enum Value { Arr, Obj }
    impl Value {
        fn serialize<T: Serializer>(&self, serializer: T) -> Result<T::Ok, T::Error> {
            match self {
                Value::Arr => { use ser::SerializeSeq; let seq = tri!(serializer.serialize_seq(Some(0))); seq.end() }
                Value::Obj => { use ser::SerializeMap; let map = tri!(serializer.serialize_map(Some(0))); map.end() }
            }
        }
    }
    pub fn main() { let mut s = S { out: String::new() }; let _ = Value::Obj.serialize(&mut s); let _ = Value::Arr.serialize(&mut s); println!("{}", s.out); }
}

fn main() {
    p1::main();
    r1::main();
    r4::main();
    r7::main();
    f1::main();
    f2::main();
    c1::main();
    c2::main();
    m1::main();
    m6::main();
    m8::main();
    m9::main();
    t1::main();
    t2::main();
}
