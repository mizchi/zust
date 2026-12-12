// Trait objects of traits with generic supertraits: upcasts to each supertrait's object (the vtable of a generic
// supertrait embeds its own table), calls of a supertrait named twice with other arguments, `<dyn Tr>::m(x)` and
// upcasts that drop the principal trait.

mod upcasts {
    use std::fmt::Display;
    trait Bar<T> { fn bar(&self) -> String; }
    trait Foo<T>: Bar<i32> + Bar<T> { fn foo(&self) -> u8 { 1 } }
    struct S2(u8);
    impl Bar<i32> for S2 { fn bar(&self) -> String { format!("i32:{}", self.0) } }
    impl Bar<bool> for S2 { fn bar(&self) -> String { format!("bool:{}", self.0) } }
    impl Foo<bool> for S2 {}
    impl Drop for S2 { fn drop(&mut self) { println!("drop S2 {}", self.0); } }

    trait C<T> { fn c(&self) -> String; }
    trait B<T>: C<T> { fn b(&self) -> String; }
    trait A<T>: B<T> + Display { fn a(&self) -> String; }
    struct W(u32);
    impl C<u8> for W { fn c(&self) -> String { format!("c8 {}", self.0) } }
    impl B<u8> for W { fn b(&self) -> String { format!("b8 {}", self.0) } }
    impl A<u8> for W { fn a(&self) -> String { format!("a8 {}", self.0) } }
    impl C<u16> for W { fn c(&self) -> String { format!("c16 {}", self.0) } }
    impl B<u16> for W { fn b(&self) -> String { format!("b16 {}", self.0) } }
    impl A<u16> for W { fn a(&self) -> String { format!("a16 {}", self.0) } }
    impl Display for W { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "W{}", self.0) } }

    trait Get<T> { fn get(&self) -> T; }
    trait Both: Get<u8> + Get<String> { fn both(&self) -> u8 { 9 } }
    struct G;
    impl Get<u8> for G { fn get(&self) -> u8 { 42 } }
    impl Get<String> for G { fn get(&self) -> String { "str".to_string() } }
    impl Both for G {}

    fn up<T>(x: &dyn A<T>) -> &dyn B<T> { x }
    fn up2<T>(x: &dyn B<T>) -> &dyn C<T> { x }

    pub fn run() {
        let s = S2(3);
        let f: &dyn Foo<bool> = &s;
        let p: &dyn Bar<i32> = f;
        let q: &dyn Bar<bool> = f;
        println!("{} {} {}", p.bar(), q.bar(), f.foo());
        let bx: Box<dyn Foo<bool>> = Box::new(S2(7));
        let bb: Box<dyn Bar<i32>> = bx;
        println!("{}", bb.bar());
        drop(bb);
        let w = W(5);
        let a8: &dyn A<u8> = &w;
        let a16: &dyn A<u16> = &w;
        println!("{} {} {}", a8.a(), up(a8).b(), up2(up(a8)).c());
        println!("{} {} {}", a16.a(), up(a16).b(), up2(up(a16)).c());
        let d: &dyn Display = a16;
        println!("{} {}", d, a8 as &dyn Display);
        let c8: &dyn C<u8> = a8;
        println!("{}", c8.c());
        let g = G;
        let both: &dyn Both = &g;
        let g8: &dyn Get<u8> = both;
        let gs: &dyn Get<String> = both;
        println!("{} {} {}", g8.get(), gs.get(), both.both());
        let bw: Box<dyn A<u16>> = Box::new(W(11));
        let bc: Box<dyn C<u16>> = bw;
        println!("{}", bc.c());
    }
}

mod repeated {
    pub trait CompareTo<T> { fn same_as(&self, t: T) -> bool; }
    pub trait CompareToInts: CompareTo<i64> + CompareTo<u64> {}
    impl CompareTo<i64> for i64 { fn same_as(&self, t: i64) -> bool { *self == t } }
    impl CompareTo<u64> for i64 { fn same_as(&self, t: u64) -> bool { *self == (t as i64) } }
    impl CompareToInts for i64 {}
    fn with_obj(c: &dyn CompareToInts) -> (bool, bool) { (c.same_as(22_i64), c.same_as(23_u64)) }
    fn with_ufcs<C: CompareToInts>(c: &C) -> (bool, bool) {
        (<dyn CompareToInts>::same_as(c, 22_i64), <dyn CompareToInts>::same_as(c, 22_u64))
    }

    pub trait Tr { fn m(&self, x: u8) -> u8; }
    pub trait Sub: Tr {}
    impl Tr for u8 { fn m(&self, x: u8) -> u8 { *self + x } }
    impl Sub for u8 {}
    fn g<C: Sub>(c: &C) -> u8 { <dyn Sub>::m(c, 2) }

    pub fn run() {
        println!("repeated: {:?} {:?}", with_obj(&22), with_ufcs(&22));
        let d: &dyn Tr = &3u8;
        println!("ufcs: {} {} {}", <dyn Tr>::m(d, 1), <dyn Tr>::m(&5u8, 1), g(&7u8));
    }
}

mod principal {
    pub trait Tr { fn name(&self) -> u8; }
    pub struct D(pub u8);
    impl Tr for D { fn name(&self) -> u8 { self.0 } }
    impl Drop for D { fn drop(&mut self) { println!("drop D {}", self.0); } }

    pub fn run() {
        let b: Box<dyn Tr + Send> = Box::new(D(1));
        println!("principal: {}", b.name());
        let s: Box<dyn Send> = b;
        println!("principal: before drop");
        drop(s);
        let r: &(dyn Tr + Sync) = &D(2);
        let _: &dyn Sync = r;
        println!("principal: end");
    }
}

mod any_super {
    // `Any` as a supertrait: a `dyn Component` or `dyn Plugin + ..` upcast to `dyn Any` (by reference, in a box, from a
    // supertrait's supertrait), and `type_id` called through the object.
    use std::any::{Any, TypeId};
    use std::fmt::Debug;
    pub trait Component: Any + Debug {
        fn name(&self) -> &'static str;
        fn as_any(&self) -> &dyn Any;
    }
    #[derive(Debug)]
    pub struct Pos(i32, i32);
    #[derive(Debug)]
    pub struct Vel(f32);
    impl Component for Pos {
        fn name(&self) -> &'static str { "pos" }
        fn as_any(&self) -> &dyn Any { self }
    }
    impl Component for Vel {
        fn name(&self) -> &'static str { "vel" }
        fn as_any(&self) -> &dyn Any { self }
    }
    pub trait Plugin: Any + Send { fn id(&self) -> u32; }
    pub struct P1;
    impl Plugin for P1 { fn id(&self) -> u32 { 7 } }
    pub trait Deep: Component {}
    impl Deep for Pos {}
    impl dyn Component {
        // (an inherent method of the object that casts its receiver, in a generic fn)
        fn downcast_ref<T: 'static>(&self) -> Option<&T> {
            let this = self as &dyn Any;
            this.downcast_ref::<T>()
        }
    }

    pub fn run() {
        let cs: Vec<Box<dyn Component>> = vec![Box::new(Pos(1, 2)), Box::new(Vel(0.5))];
        for c in &cs {
            let a: &dyn Any = &**c;
            let b = c.as_any();
            println!("{} {:?} {} {}", c.name(), c, a.is::<Pos>(), b.downcast_ref::<Vel>().map_or(-1.0, |v| v.0));
            println!("{} {:?}", (**c).type_id() == TypeId::of::<Pos>(), c.downcast_ref::<Pos>().map(|p| p.1));
        }
        let boxed: Box<dyn Component> = Box::new(Pos(3, 4));
        let any: Box<dyn Any> = boxed;
        println!("{:?}", any.downcast::<Pos>().map(|p| p.0 + p.1).ok());
        let p: Box<dyn Plugin> = Box::new(P1);
        println!("{}", p.id());
        let pa: Box<dyn Any + Send> = p;
        println!("{}", pa.is::<P1>());
        let d: &dyn Deep = &Pos(5, 6);
        let da: &dyn Any = d;
        let dc: &dyn Component = d;
        println!("{:?} {} {:?}", da.downcast_ref::<Pos>(), dc.name(), dc.as_any().downcast_ref::<Pos>());
    }
}

fn main() {
    upcasts::run();
    repeated::run();
    principal::run();
    any_super::run();
}
