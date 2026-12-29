// (items written in the bodies of fns, beside others of their names elsewhere: each program is a module)
#![allow(warnings)]
mod p_closure_param {
    fn a() -> u8 { fn f() -> u8 { 1 } f() }
    pub fn main() { let v: Vec<u8> = vec![1, 2].into_iter().map(|f| f + 1).collect(); println!("{} {:?}", a(), v); }
}
mod p_field {
    struct S { f: fn() -> u8 }
    fn a() -> u8 { fn f() -> u8 { 1 } f() }
    fn g() -> u8 { 8 }
    pub fn main() { let s = S { f: g }; println!("{} {}", a(), (s.f)()); }
}
mod p_gen_t {
    fn a() -> u8 { struct T(u8); T(1).0 }
    fn b<T: Copy>(t: T) -> T { t }
    pub fn main() { println!("{} {}", a(), b(3)); }
}
mod p_glob {
    mod m { pub fn g() -> u8 { 2 } }
    use m::*;
    fn a() -> u8 { fn g() -> u8 { 1 } g() }
    pub fn main() { println!("{} {}", a(), g()); }
}
mod p_imp_as {
    use std::cmp::max as big;
    fn a() -> u8 { fn big(x: u8) -> u8 { x } big(1) }
    pub fn main() { println!("{} {}", a(), big(3, 4)); }
}
mod p_imp_block {
    fn a() -> u8 { struct Cell(u8); Cell(1).0 }
    fn b() -> u8 { use std::cell::Cell; Cell::new(4).get() }
    pub fn main() { println!("{} {}", a(), b()); }
}
mod p_imp_const {
    use std::f64::consts::PI;
    fn a() -> u8 { const PI: u8 = 3; PI }
    pub fn main() { println!("{} {}", a(), PI); }
}
mod p_imp_dur {
    use std::time::Duration;
    fn a() -> u8 { enum Duration { A } match Duration::A { Duration::A => 1 } }
    pub fn main() { println!("{} {:?}", a(), Duration::from_secs(1)); }
}
mod p_imp_fn {
    use std::mem::swap;
    fn a() -> u8 { fn swap(x: u8) -> u8 { x + 1 } swap(3) }
    pub fn main() { let (mut x, mut y) = (1, 2); swap(&mut x, &mut y); println!("{} {} {}", a(), x, y); }
}
mod p_imp_fnlocal2 {
    fn b() -> u8 { use std::cell::Cell; Cell::new(4).get() }
    pub fn main() { fn a() -> u8 { struct Cell(u8); Cell(1).0 } println!("{} {}", a(), b()); }
}
mod p_imp_in_mod {
    mod m { use std::cmp::max; pub fn f() -> i32 { max(3, 4) } }
    fn a() -> u8 { fn max(x: u8) -> u8 { x } max(1) }
    pub fn main() { println!("{} {}", a(), m::f()); }
}
mod p_imp_map {
    use std::collections::HashMap;
    fn a() -> usize { struct HashMap { n: usize } let h = HashMap { n: 4 }; h.n }
    pub fn main() { let mut m: HashMap<u8, u8> = HashMap::new(); m.insert(1, 2); println!("{} {}", a(), m.len()); }
}
mod p_imp_struct {
    use std::rc::Rc;
    fn a() -> u8 { struct Rc(u8); let r = Rc(3); r.0 }
    pub fn main() { let r: Rc<u8> = Rc::new(5); println!("{} {}", a(), r); }
}
mod p_imp_trait {
    use std::fmt::Write;
    fn a() -> u8 { trait Write { fn w(&self) -> u8 { 1 } } impl Write for u8 {} 1u8.w() }
    pub fn main() { let mut s = String::new(); write!(s, "x").unwrap(); s.write_str("y").unwrap(); println!("{} {}", a(), s); }
}
mod p_local_const {
    fn a() -> u8 { const N: u8 = 1; N }
    fn b<const N: usize>() -> usize { N }
    pub fn main() { println!("{} {}", a(), b::<4>()); }
}
mod p_local_fn {
    fn a() -> u8 { fn n() -> u8 { 1 } n() }
    fn b() -> u8 { let n = 5; n }
    fn c(n: u8) -> u8 { n + 1 }
    pub fn main() { println!("{} {} {}", a(), b(), c(2)); }
}
mod p_macro {
    macro_rules! m { () => { 7 } }
    fn a() -> u8 { fn m() -> u8 { 1 } m() }
    pub fn main() { println!("{} {}", a(), m!()); }
}
mod p_method {
    struct S; impl S { fn len(&self) -> u8 { 3 } fn new() -> S { S } }
    fn a() -> u8 { fn len() -> u8 { 1 } fn new() -> u8 { 1 } len() + new() }
    pub fn main() { println!("{} {} {}", a(), S::new().len(), "abc".len()); }
}
mod p_mod_item {
    mod m { pub struct It(pub u8); pub fn f() -> It { It(2) } }
    fn a() -> u8 { struct It(u8); It(1).0 }
    pub fn main() { println!("{} {}", a(), m::f().0); }
}
mod p_mod_item2 {
    mod m { pub fn a() -> u8 { fn g() -> u8 { 1 } g() } }
    mod n { pub fn g() -> u8 { 2 } pub fn b() -> u8 { g() } }
    pub fn main() { println!("{} {}", m::a(), n::b()); }
}
mod p_pat {
    fn a() -> u8 { const X: u8 = 1; X }
    pub fn main() { let X = 5; println!("{} {}", a(), X); }
}
mod p_pat2 {
    fn a() -> u8 { struct K; let _ = K; 1 }
    pub fn main() { match 5 { K => println!("{} {}", a(), K) } }
}
mod p_pre_box {
    fn a() -> u8 { struct Box(u8); Box(3).0 }
    pub fn main() { let v: Box<u8> = Box::new(1); println!("{} {}", a(), v); }
}
mod p_pre_clone {
    fn a() -> u8 { trait Clone { fn clone(&self) -> u8 { 9 } } struct S; impl Clone for S {} Clone::clone(&S) }
    #[derive(Clone, Debug)] struct T(u8);
    pub fn main() { println!("{} {:?}", a(), T(1).clone()); }
}
mod p_pre_debug {
    fn a() -> u8 { struct Debug(u8); Debug(3).0 }
    #[derive(Debug)] struct T(u8);
    pub fn main() { println!("{} {:?}", a(), T(1)); }
}
mod p_pre_drop {
    fn a() -> u8 { fn drop(x: u8) -> u8 { x } drop(3) }
    pub fn main() { let v = vec![1]; drop(v); println!("{}", a()); }
}
mod p_pre_iter {
    fn a() -> u8 { trait Iterator { fn next(&self) -> u8 { 9 } } impl Iterator for u8 {} Iterator::next(&1u8) }
    fn b<I: Iterator<Item = u8>>(mut i: I) -> u8 { i.next().unwrap() }
    pub fn main() { println!("{} {}", a(), b(vec![4u8].into_iter())); }
}
mod p_pre_opt {
    fn a() -> u8 { enum Option { Some(u8), None } match Option::Some(3) { Option::Some(x) => x, Option::None => 0 } }
    pub fn main() { let v: Option<u8> = Some(1); println!("{} {:?}", a(), v); }
}
mod p_pre_result {
    fn a() -> u8 { type Result = u8; let r: Result = 3; r }
    fn b() -> Result<u8, u8> { Ok(1) }
    pub fn main() { println!("{} {:?}", a(), b()); }
}
mod p_pre_string {
    fn a() -> u8 { struct String { k: u8 } String { k: 7 }.k }
    pub fn main() { let v: String = String::from("x"); println!("{} {}", a(), v); }
}
mod p_pre_vec {
    fn a() -> u8 { struct Vec(u8); Vec(7).0 }
    pub fn main() { let v: Vec<u8> = Vec::new(); println!("{} {}", a(), v.len()); }
}
mod p_std_path {
    fn a() -> u8 { fn min(x: u8) -> u8 { x } min(1) }
    pub fn main() { println!("{} {}", a(), std::cmp::min(4, 5)); }
}
mod p_typ {
    type W = u16;
    fn a() -> u8 { type W = u8; let w: W = 1; w }
    pub fn main() { let w: W = 300; println!("{} {}", a(), w); }
}
mod p_variant {
    enum E { A(u8), B } use E::*;
    fn a() -> u8 { struct A(u8); A(1).0 }
    pub fn main() { let e = A(4); println!("{} {}", a(), match e { A(x) => x, B => 0 }); }
}
mod p_m1 {
    fn f() {
        mod bar { pub enum foo { alpha, beta(i32) } }
        use bar::foo::{alpha, beta};
        let x = alpha;
        match x { alpha => println!("a"), beta(_) => {} }
    }
    pub fn main() { f() }
}
mod p_m2 {
    fn f() {
        mod bar { pub enum Foo { Alpha, Beta(i32) } }
        use bar::Foo::{Alpha, Beta};
        let x = Alpha;
        match x { Alpha => println!("a"), Beta(_) => {} }
    }
    pub fn main() { f() }
}
mod p_m3 {
    fn f() {
        enum Foo { Alpha, Beta(i32) }
        use Foo::{Alpha, Beta};
        let x = Alpha;
        match x { Alpha => println!("a"), Beta(_) => {} }
        use Foo::*;
        let y = Beta(2);
        if let Beta(n) = y { println!("{n}"); }
    }
    pub fn main() { f() }
}
mod p_m4 {
    fn f() {
        enum foo { alpha, beta(i32) }
        use foo::{alpha, beta};
        let x = alpha;
        match x { alpha => println!("a"), beta(_) => {} }
    }
    pub fn main() { f() }
}
mod p_m5 {
    fn f() {
        mod bar { pub mod baz { pub enum Foo { Alpha, Beta(i32) } pub fn g() -> i32 { 3 } pub const K: i32 = 4; } }
        use bar::baz::Foo::{self, *};
        use bar::baz::{g, K as Q};
        let x = Alpha;
        match x { Alpha => println!("a {} {}", g(), Q), Beta(_) => {} }
        match x { Foo::Alpha => println!("a {} {}", g(), Q), Beta(_) => {} }
    }
    pub fn main() { f() }
}
mod p_m6 {
    enum foo { alpha, beta(i32) }
    use foo::{alpha, beta};
    fn f() {
        let x = alpha;
        match x { alpha => println!("a"), beta(_) => {} }
    }
    pub fn main() { f() }
}
mod p_m7 {
    fn f(x: i32) {
        mod bar { pub const lower: i32 = 1; pub const UP: i32 = 2; pub static st: i32 = 3; pub struct U; pub struct T(pub i32); }
        match x { bar::lower => println!("low"), bar::UP => println!("up"), _ => println!("other {}", bar::st) }
        use bar::{lower as l2, UP, U, T};
        match x { l2 => println!("low"), UP => println!("up"), _ => println!("other") }
        let U = U; let T(n) = T(4);
        println!("{} {n}", bar::lower);
    }
    pub fn main() { f(1); f(2); f(3); }
}
mod p_m8 {
    fn f(x: i32) {
        mod a { pub mod b { pub fn g() -> i32 { super::h() + self::k() } pub fn k() -> i32 { 1 } pub struct S { pub v: i32 } impl S { pub fn new() -> Self { S { v: 7 } } } } pub fn h() -> i32 { 10 } }
        use a::b;
        use a::b::S;
        fn inner() -> i32 { a::b::g() + b::k() }
        let s: S = b::S::new();
        println!("{} {} {}", a::b::g(), s.v, 0);
    }
    pub fn main() { f(1); }
}
mod p_m9 {
    fn f(x: i32) -> i32 {
        if x > 0 {
            mod m { pub enum E { A, B } pub trait T { fn t(&self) -> i32; } impl T for i32 { fn t(&self) -> i32 { *self } } }
            use m::{E, E::*, T};
            match A { A => x.t(), B => 0 }
        } else {
            mod m { pub enum E { A, B } pub trait T { fn t(&self) -> i32; } impl T for i32 { fn t(&self) -> i32 { *self * 2 } } }
            use m::{E, E::*, T};
            match B { A => 0, E::B => x.t() }
        }
    }
    pub fn main() { println!("{} {}", f(3), f(-4)); }
}
mod p_n1 {
    fn h() -> i32 { 100 }
    fn f() -> i32 {
        fn h() -> i32 { 1 }
        mod a { pub fn g() -> i32 { super::h() } pub fn h() -> i32 { 5 } pub fn s() -> i32 { self::h() } pub fn t() -> i32 { crate::p_n1::h() } }
        let h2 = h();
        a::g() + a::s() * 1000 + h2 + a::t() * 10000
    }
    pub fn main() { println!("{}", f()); }
}
mod p_n2 {
    fn f() -> i32 {
        mod a { #[derive(Debug, Clone, Default, PartialEq)] pub struct P { pub x: i32 } impl P { pub fn x(&self) -> i32 { self.x + crate::p_n2::k() } }
            pub mod in_ { use super::P; pub fn mk(x: i32) -> P { P { x } } pub fn mk2(x: i32) -> super::P { super::P { x } } pub fn d() -> super::P { super::P::default() } } pub fn q() -> i32 { let h = 3; let q2 = self::in_::mk(h).x; q2 } }
        let p = a::in_::mk(4);
        let q = a::in_::mk2(5);
        println!("{:?} {:?} {:?} {}", p, q, a::in_::d(), a::q());
        p.x() + q.x
    }
    mod z { pub fn r() -> i32 { mod a { pub fn l() -> i32 { super::own() } } fn own() -> i32 { 1 } a::l() + own() } fn own() -> i32 { 50 } }
    fn k() -> i32 { 7 }
    pub fn main() { println!("{} {}", 0, z::r()); }
}
mod p_n3 {
    pub fn main() {
        mod shapes {
            pub trait Area { fn area(&self) -> f64; fn name(&self) -> String { "shape".into() } }
            pub struct Sq(pub f64);
            pub struct Ci { pub r: f64 }
            impl Area for Sq { fn area(&self) -> f64 { self.0 * self.0 } fn name(&self) -> String { "sq".into() } }
            impl Area for Ci { fn area(&self) -> f64 { 3.0 * self.r * self.r } }
            pub fn total(v: &[Box<dyn Area>]) -> f64 { v.iter().map(|s| s.area()).sum() }
            pub const N: usize = 2;
            pub type B = Box<dyn Area>;
            pub static NAME: &str = "shapes";
            pub mod util { pub fn dbl(x: f64) -> f64 { x * 2.0 * super::N as f64 } }
        }
        use shapes::{Area, Ci, Sq, B};
        let v: Vec<B> = vec![Box::new(Sq(2.0)), Box::new(Ci { r: 1.0 })];
        let arr = [0; shapes::N];
        println!("{} {} {} {} {}", shapes::total(&v), shapes::util::dbl(1.5), v[1].name(), arr.len(), shapes::NAME);
        for s in &v { println!("{} {}", s.name(), s.area()); }
    }
}
mod p_n4 {
    mod outer {
        pub fn f() -> i32 {
            mod a { pub enum E { X(i32), Y { v: i32 }, Z } pub const X: i32 = 3; }
            use a::E::{self, *};
            let e = [X(1), Y { v: 2 }, Z, E::X(5)];
            e.iter().map(|e| match e { X(n) => *n, Y { v } => v * 10, Z => 100 }).sum::<i32>() + a::X * 1000
        }
    }
    pub fn main() {
        println!("{}", outer::f());
        let c = || { mod b { pub fn t() -> u8 { 9 } } b::t() };
        println!("{}", c());
        impl T { fn new() -> T { mod q { pub fn init() -> u8 { 77 } } T(q::init()) } }
        struct T(u8);
        println!("{}", T::new().0);
    }
}
mod p_n5 {
    macro_rules! gen { ($n:ident, $v:expr) => { mod $n { pub fn get() -> i32 { $v } pub struct S; impl S { pub fn m(&self) -> i32 { self::get() + 1 } } } } }
    pub fn main() {
        gen!(aa, 1);
        gen!(bb, 2);
        println!("{} {} {} {}", aa::get(), bb::get(), aa::S.m(), bb::S.m());
    }
}
mod p_d4 {
    fn outer() {
        trait Handler { fn call(&self, x: u8) -> u8; }
        impl<F: Fn(u8) -> u8> Handler for F { fn call(&self, x: u8) -> u8 { self(x) + 10 } }
        let f: &dyn Fn(u8) -> u8 = &|x| x;
        println!("{}", f.call(1));
    }
    pub fn main() { outer(); }
}
mod p_d5 {
    pub fn main() {
        trait Handler { fn callx(&self, x: u8) -> u8; }
        impl<F: Fn(u8) -> u8> Handler for F { fn callx(&self, x: u8) -> u8 { self(x) + 10 } }
        let f: &dyn Fn(u8) -> u8 = &|x| x;
        println!("{}", f.callx(1));
    }
}
mod p_d8 {
    pub fn main() {
        trait Handler { fn callx(&self) -> u8; }
        impl<F: std::fmt::Debug> Handler for F { fn callx(&self) -> u8 { 10 } }
        let f: &dyn std::fmt::Debug = &1;
        println!("{}", f.callx());
    }
}
mod p_s1 {
    #[derive(Debug)]
    struct S0(usize);
    impl S0 {
        fn foo() -> S0 {
            const C: S0 = Self(0);
            fn bar() -> S0 { Self(1) }
            println!("{:?}", C);
            bar()
        }
        fn pat(self) -> usize {
            fn q(s: S0) -> usize { let Self(n) = s; n }
            fn m(s: S0) -> usize { match s { Self(n) => n } }
            fn f() -> Vec<S0> { vec![1, 2].into_iter().map(Self).collect() }
            println!("{:?}", f());
            q(S0(3)) + m(S0(4))
        }
    }
    #[derive(Debug)]
    struct U;
    impl U { fn a() -> U { fn b() -> U { Self } b() } }
    mod m {
        #[derive(Debug)]
        pub struct T(pub u8);
        impl T { pub fn a() -> T { fn b() -> T { Self(9) } b() } }
    }
    pub fn main() { println!("{:?} {} {:?} {:?}", S0::foo(), S0(1).pat(), U::a(), m::T::a()); }
}
mod p_q1 {
    // (the names a pattern's paths write, of the block's own items: none is a binding of the pattern)
    trait N { const K: u8; }
    #[derive(Clone, Copy)]
    struct G<P>(P);
    fn first() -> [u8; 8] {
        trait Tr { const C: u8; const D: u8 = 9; }
        struct S;
        type Al = S;
        enum E { V { y: u8 } }
        impl<T> Tr for G<T> { const C: u8 = 1; }
        impl Tr for u8 { const C: u8 = 2; }
        impl Tr for S { const C: u8 = 3; }
        impl S { const Q: u8 = 4; }
        fn of<P>(x: u8) -> bool { match x { <G<P> as Tr>::C => true, _ => false } }
        fn one(x: u8) -> u8 {
            match x { <G<S> as Tr>::C => 10, 0 | <u8 as Tr>::C => 20, <Al as Tr>::C => 30, <S>::Q => 40, 8..=<S as Tr>::D => 50, _ => 0 }
        }
        fn two(x: u8) -> u8 {
            let <u8 as Tr>::C = x else { return 1 };
            match (E::V { y: x }) { E::V { y: <S as Tr>::C } => 2, E::V { y } => y + 3 }
        }
        let three = |x: u8| if let Some(<S as Tr>::C) = Some(x) { 6 } else { 7 };
        [of::<u8>(1) as u8, one(1), one(2), one(3), one(4), one(9), two(2), three(3)]
    }
    fn second<T: N>() -> u8 {
        trait Tr { const C: u8; }
        impl<T: N> Tr for T { const C: u8 = T::K; }
        struct S;
        impl N for S { const K: u8 = 5; }
        <S as Tr>::C + T::K
    }
    impl N for i8 { const K: u8 = 6; }
    pub fn main() { println!("{:?} {}", first(), second::<i8>()); }
}
mod p_s2 {
    // (`Self(..)` in an impl or a trait of the fn, after an attribute, `unsafe` or `pub`: of that one's type)
    #[derive(Debug)]
    struct S(u8);
    #[derive(Debug)]
    struct Q(String);
    trait Mk { fn mk() -> Self; }
    unsafe trait Uk { fn uk() -> Self; }
    impl S {
        fn a() -> (S, Q, Q, Q) {
            fn b() -> (S, Q, Q, Q) {
                #[allow(dead_code)]
                impl Q { fn new(s: &str) -> Self { Self(s.to_string()) } }
                #[allow(unused)]
                impl Mk for Q { fn mk() -> Self { let q = Self("mk".to_string()); q } }
                unsafe impl Uk for Q { fn uk() -> Self { Self("uk".to_string()) } }
                fn plain(q: impl Fn(u8) -> S) -> impl Fn(u8) -> S { let _ = Self(0); q }
                (plain(Self)(1), Q::new("new"), Q::mk(), Q::uk())
            }
            b()
        }
    }
    pub fn main() { println!("{:?}", S::a()); }
}
mod p_s3 {
    // (`Self(..)` beside const arguments in braces: of the impl in the fn, and of the impl around the fn)
    #[derive(Debug)]
    struct S(i32);
    #[derive(Debug)]
    struct Q(i32);
    trait Made<const N: usize> { fn made() -> Self; }
    trait Two<const A: usize, const B: usize> { fn two() -> i32; }
    impl S {
        fn a() -> (S, Q, Q, Q, Q) {
            fn b() -> (S, Q, Q, Q, Q) {
                impl Made<{ 0 }> for Q { fn made() -> Self { Self(10) } }
                impl Made<{ 1 << 2 }> for Q where [u8; { 3 }]: Sized { fn made() -> Self { Self(20) } }
                impl From<fn(i32) -> i32> for Q { fn from(f: fn(i32) -> i32) -> Self { Self(f(3)) } }
                impl From<Vec<Vec<i32>>> for Q { fn from(v: Vec<Vec<i32>>) -> Self { Self(v.len() as i32) } }
                fn double(x: i32) -> i32 { x * 2 }
                let zero = <Q as Made<0>>::made();
                (Self(1), zero, <Q as Made<4>>::made(), Q::from(double as fn(i32) -> i32), Q::from(vec![vec![1], vec![2]]))
            }
            b()
        }
    }
    impl Made<{ 2 }> for S { fn made() -> Self { fn b() -> S { Self(4) } b() } }
    impl Two<{ 2 }, { 1 + { 3 } }> for S { fn two() -> i32 { fn b() -> S { Self(5) } b().0 } }
    pub fn main() { println!("{:?} {:?} {}", S::a(), <S as Made<2>>::made(), <S as Two<2, 4>>::two()); }
}
mod p_s4 {
    // (const arguments in braces in the heads of a fn's structs and enums)
    trait At<const N: usize> { fn at(&self) -> usize { N } }
    struct S;
    impl At<{ 5 }> for S {}
    pub fn main() {
        struct W<const N: usize = { 1 + 2 }>(i32);
        impl<const N: usize> W<N> { fn n(&self) -> usize { N + self.0 as usize } }
        struct H<T: At<{ 5 }>> { t: T }
        impl<T> H<T> where T: At<{ 5 }>, { fn g(&self) -> usize { self.t.at() } }
        enum E<T> where T: At<{ 5 }>, { A(T), B }
        fn f(w: W) -> usize { w.n() }
        println!("{} {} {}", f(W(10)), H { t: S }.g(), [E::A(S), E::B].iter().map(|e| if let E::A(s) = e { s.at() } else { 1 }).sum::<usize>());
    }
}
fn main() {
    p_closure_param::main();
    p_field::main();
    p_gen_t::main();
    p_glob::main();
    p_imp_as::main();
    p_imp_block::main();
    p_imp_const::main();
    p_imp_dur::main();
    p_imp_fn::main();
    p_imp_fnlocal2::main();
    p_imp_in_mod::main();
    p_imp_map::main();
    p_imp_struct::main();
    p_imp_trait::main();
    p_local_const::main();
    p_local_fn::main();
    p_macro::main();
    p_method::main();
    p_mod_item::main();
    p_mod_item2::main();
    p_pat::main();
    p_pat2::main();
    p_pre_box::main();
    p_pre_clone::main();
    p_pre_debug::main();
    p_pre_drop::main();
    p_pre_iter::main();
    p_pre_opt::main();
    p_pre_result::main();
    p_pre_string::main();
    p_pre_vec::main();
    p_std_path::main();
    p_typ::main();
    p_variant::main();
    p_m1::main();
    p_m2::main();
    p_m3::main();
    p_m4::main();
    p_m5::main();
    p_m6::main();
    p_m7::main();
    p_m8::main();
    p_m9::main();
    p_n1::main();
    p_n2::main();
    p_n3::main();
    p_n4::main();
    p_n5::main();
    p_d4::main();
    p_d5::main();
    p_d8::main();
    p_s1::main();
    p_q1::main();
    p_s2::main();
    p_s3::main();
    p_s4::main();
}
