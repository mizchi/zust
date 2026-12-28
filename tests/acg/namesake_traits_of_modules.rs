// Two traits of one name, each in a module of its own, with impls for the same types: a call through a type's path, a
// method and a fn's value are those of the trait in scope
struct S;

mod a {
    pub trait Tr {
        fn mk() -> u32;
        fn m(&self) -> u32;
        fn provided() -> u32 {
            1
        }
        fn both() -> u32 {
            Self::mk() + Self::provided()
        }
    }
    impl Tr for u8 {
        fn mk() -> u32 { 10 }
        fn m(&self) -> u32 { 100 }
    }
    impl Tr for crate::S {
        fn mk() -> u32 { 11 }
        fn m(&self) -> u32 { 101 }
        fn provided() -> u32 { 2 }
    }
    impl Tr for [u8] {
        fn mk() -> u32 { 12 }
        fn m(&self) -> u32 { 102 }
    }
    impl Tr for (u8, u8) {
        fn mk() -> u32 { 13 }
        fn m(&self) -> u32 { 103 }
    }
    impl<'a> Tr for &'a str {
        fn mk() -> u32 { 14 }
        fn m(&self) -> u32 { 104 }
    }
    impl Tr for Vec<u8> {
        fn mk() -> u32 { 15 }
        fn m(&self) -> u32 { 105 }
    }
    pub fn all() -> Vec<u32> {
        fn nested() -> u32 {
            u8::mk() + <[u8] as Tr>::mk()
        }
        let f = u8::mk;
        let g: fn() -> u32 = <(u8, u8)>::mk;
        vec![
            u8::mk(), crate::S::mk(), <[u8]>::mk(), <(u8, u8)>::mk(), <&str>::mk(), <Vec<u8>>::mk(),
            1u8.m(), crate::S.m(), [1u8][..].m(), (1u8, 2u8).m(), "".m(), vec![1u8].m(),
            u8::provided(), crate::S::provided(), <[u8]>::provided(), <(u8, u8)>::provided(), <&str>::provided(),
            u8::both(), <crate::S as Tr>::both(), Tr::m(&1u8), nested(), f(), g(),
        ]
    }
}

mod b {
    pub trait Tr {
        fn mk() -> u32;
        fn m(&self) -> u32;
        fn provided() -> u32 {
            3
        }
        fn both() -> u32 {
            Self::mk() + Self::provided()
        }
    }
    impl Tr for u8 {
        fn mk() -> u32 { 20 }
        fn m(&self) -> u32 { 200 }
        fn provided() -> u32 { 4 }
    }
    impl Tr for crate::S {
        fn mk() -> u32 { 21 }
        fn m(&self) -> u32 { 201 }
    }
    impl Tr for [u8] {
        fn mk() -> u32 { 22 }
        fn m(&self) -> u32 { 202 }
    }
    impl Tr for (u8, u8) {
        fn mk() -> u32 { 23 }
        fn m(&self) -> u32 { 203 }
    }
    impl<'a> Tr for &'a str {
        fn mk() -> u32 { 24 }
        fn m(&self) -> u32 { 204 }
    }
    impl Tr for Vec<u8> {
        fn mk() -> u32 { 25 }
        fn m(&self) -> u32 { 205 }
    }
    pub fn all() -> Vec<u32> {
        fn nested() -> u32 {
            u8::mk() + <[u8] as Tr>::mk()
        }
        let f = u8::mk;
        let g: fn() -> u32 = <(u8, u8)>::mk;
        vec![
            u8::mk(), crate::S::mk(), <[u8]>::mk(), <(u8, u8)>::mk(), <&str>::mk(), <Vec<u8>>::mk(),
            1u8.m(), crate::S.m(), [1u8][..].m(), (1u8, 2u8).m(), "".m(), vec![1u8].m(),
            u8::provided(), crate::S::provided(), <[u8]>::provided(), <(u8, u8)>::provided(), <&str>::provided(),
            u8::both(), <crate::S as Tr>::both(), Tr::m(&1u8), nested(), f(), g(),
        ]
    }
}

fn main() {
    println!("{:?}", a::all());
    println!("{:?}", b::all());
}
