// `Vec<&'a dyn Inner<'a, W>>`: the items popped from it and pushed to another Vec, and their supertrait's Debug.

mod one_argument {
    trait Inner<W> {
        fn go(&self) -> u32;
    }
    struct P(u32);
    impl<W> Inner<W> for P {
        fn go(&self) -> u32 {
            self.0
        }
    }
    struct Ctx<'a, W> {
        inner: Vec<&'a dyn Inner<W>>,
        w: W,
    }
    impl<'a, W> Ctx<'a, W> {
        fn d(&mut self) {
            let mut n = Vec::new();
            if let Some(i) = self.inner.pop() {
                n.push(i);
            }
            println!("{}", n.len());
        }
    }
    pub fn module_main() {
        let p = P(3);
        let mut c = Ctx {
            inner: vec![&p],
            w: String::new(),
        };
        c.d();
        println!("{}", c.inner.len());
    }
}

mod with_a_lifetime {
    trait Inner<'a, W> {
        fn go(&self) -> u32;
    }
    struct P(u32);
    impl<'a, W> Inner<'a, W> for P {
        fn go(&self) -> u32 {
            self.0
        }
    }
    struct Ctx<'a, W> {
        inner: Vec<&'a dyn Inner<'a, W>>,
        w: W,
    }
    impl<'a, W> Ctx<'a, W> {
        fn d(&mut self) {
            let mut n = Vec::new();
            if let Some(i) = self.inner.pop() {
                n.push(i);
            }
            println!("{}", n.len());
        }
    }
    pub fn module_main() {
        let p = P(3);
        let mut c = Ctx {
            inner: vec![&p],
            w: String::new(),
        };
        c.d();
        println!("{}", c.inner.len());
    }
}

mod swapped {
    use std::fmt::{self, Write};
    trait Out: fmt::Write {}
    impl Out for String {}
    trait Inner<'a, W: 'a + Out>: fmt::Debug {
        fn go(&'a self, c: &mut Ctx<'a, W>) -> fmt::Result;
        fn is_fn(&self) -> bool {
            false
        }
    }
    #[derive(Debug)]
    struct P(u32);
    impl<'a, W: 'a + Out> Inner<'a, W> for P {
        fn go(&'a self, c: &mut Ctx<'a, W>) -> fmt::Result {
            write!(c.out, "<{}>", self.0)
        }
        fn is_fn(&self) -> bool {
            self.0 > 1
        }
    }
    struct Ctx<'a, W: 'a + Out> {
        out: &'a mut W,
        inner: Vec<&'a dyn Inner<'a, W>>,
    }
    impl<'a, W: 'a + Out> Ctx<'a, W> {
        fn push(&mut self, item: &'a dyn Inner<'a, W>) {
            println!("push {:?}", item);
            self.inner.push(item);
        }
        fn pop(&mut self) -> Option<&'a dyn Inner<'a, W>> {
            let p = self.inner.pop();
            println!("pop {:?}", p);
            p
        }
        fn prefixes(&mut self) -> fmt::Result {
            let mut new_inner = vec![];
            while let Some(i) = self.pop() {
                if i.is_fn() {
                    println!("save {:?}", i);
                    new_inner.push(i);
                } else {
                    i.go(self)?;
                }
            }
            new_inner.reverse();
            self.inner = new_inner;
            Ok(())
        }
        fn args(&mut self) -> fmt::Result {
            let mut saved = vec![];
            std::mem::swap(&mut saved, &mut self.inner);
            for i in saved.iter() {
                i.go(self)?;
            }
            std::mem::swap(&mut saved, &mut self.inner);
            Ok(())
        }
    }
    pub fn module_main() {
        let (a, b, d) = (P(1), P(2), P(3));
        let mut s = String::new();
        let mut c = Ctx {
            out: &mut s,
            inner: vec![],
        };
        c.push(&a);
        c.push(&b);
        c.push(&d);
        c.prefixes().unwrap();
        c.args().unwrap();
        println!("{}", s);
    }
}

mod supertrait {
    use std::fmt::{self, Write};
    trait Out: fmt::Write {}
    impl Out for String {}
    trait Dem<'a, W>: fmt::Debug
    where
        W: 'a + Out,
    {
        fn dem(&'a self, c: &mut Ctx<'a, W>) -> fmt::Result;
    }
    trait Inner<'a, W>: Dem<'a, W>
    where
        W: 'a + Out,
    {
        fn go(&'a self, c: &mut Ctx<'a, W>) -> fmt::Result;
        fn is_fn(&self) -> bool {
            false
        }
    }
    #[derive(Debug)]
    struct P(u32);
    impl<'a, W: 'a + Out> Dem<'a, W> for P {
        fn dem(&'a self, c: &mut Ctx<'a, W>) -> fmt::Result {
            write!(c.out, "d{}", self.0)
        }
    }
    impl<'a, W: 'a + Out> Inner<'a, W> for P {
        fn go(&'a self, c: &mut Ctx<'a, W>) -> fmt::Result {
            write!(c.out, "<{}>", self.0)
        }
        fn is_fn(&self) -> bool {
            self.0 > 1
        }
    }
    struct Ctx<'a, W: 'a + Out> {
        out: &'a mut W,
        inner: Vec<&'a dyn Inner<'a, W>>,
    }
    impl<'a, W: 'a + Out> Ctx<'a, W> {
        fn push(&mut self, item: &'a dyn Inner<'a, W>) {
            println!("push {:?}", item);
            self.inner.push(item);
        }
        fn pop(&mut self) -> Option<&'a dyn Inner<'a, W>> {
            let p = self.inner.pop();
            println!("pop {:?}", p);
            p
        }
        fn prefixes(&mut self) -> fmt::Result {
            let mut new_inner = vec![];
            while let Some(i) = self.pop() {
                if i.is_fn() {
                    println!("save {:?}", i);
                    new_inner.push(i);
                } else {
                    i.dem(self)?;
                    i.go(self)?;
                }
            }
            new_inner.reverse();
            self.inner = new_inner;
            Ok(())
        }
        fn args(&mut self) -> fmt::Result {
            let mut saved = vec![];
            std::mem::swap(&mut saved, &mut self.inner);
            for i in saved.iter() {
                i.dem(self)?;
                i.go(self)?;
            }
            std::mem::swap(&mut saved, &mut self.inner);
            Ok(())
        }
    }
    pub fn module_main() {
        let (a, b, d) = (P(1), P(2), P(3));
        let mut s = String::new();
        let mut c = Ctx {
            out: &mut s,
            inner: vec![],
        };
        c.push(&a);
        c.push(&b);
        c.push(&d);
        c.prefixes().unwrap();
        c.args().unwrap();
        println!("{}", s);
    }
}

// An argument of a trait object with a supertrait `Get<i32>` for a `&dyn Get<T>` gives T the supertrait's argument.
mod through_a_supertrait {
    trait Get<T> {
        fn get(&self) -> T;
    }
    trait Sub: Get<i32> {}
    trait Mid<A>: Get<Vec<A>> {}
    trait Top: Mid<u8> {
        fn name(&self) -> &'static str;
    }
    struct S;
    impl Get<i32> for S {
        fn get(&self) -> i32 {
            -4
        }
    }
    impl Sub for S {}
    struct D;
    impl Get<Vec<u8>> for D {
        fn get(&self) -> Vec<u8> {
            vec![7, 200]
        }
    }
    impl Mid<u8> for D {}
    impl Top for D {
        fn name(&self) -> &'static str {
            "d"
        }
    }
    fn get<T>(g: &dyn Get<T>) -> T {
        g.get()
    }
    fn boxed<T>(g: Box<dyn Get<T>>) -> T {
        g.get()
    }
    pub fn module_main() {
        let s: &dyn Sub = &S;
        let x = get(s);
        println!("{}", x.pow(2));
        let d: &dyn Top = &D;
        let v = get(d);
        println!(
            "{} {:?}",
            d.name(),
            v.iter().map(|b| b.wrapping_add(100)).collect::<Vec<_>>()
        );
        let m: Box<dyn Mid<u8>> = Box::new(D);
        let w = boxed(m);
        println!("{}", w[1].leading_zeros());
    }
}

// A reference or a box to an object, passed for its supertrait's, stays the subtrait's.
mod kept_by_its_reference {
    use std::fmt::Debug;
    trait Read<T> {
        fn read(&self) -> T;
    }
    trait View: Read<u32> + Debug {
        fn id(&self) -> u8;
    }
    #[derive(Debug)]
    struct N(u32);
    impl Read<u32> for N {
        fn read(&self) -> u32 {
            self.0
        }
    }
    impl View for N {
        fn id(&self) -> u8 {
            9
        }
    }
    fn read<T>(v: &dyn Read<T>) -> T {
        v.read()
    }
    fn known(v: &dyn Read<u32>) -> u32 {
        v.read()
    }
    fn show(v: &dyn Debug) -> String {
        format!("{v:?}")
    }
    fn boxed(v: Box<dyn Read<u32>>) -> u32 {
        v.read()
    }
    pub fn module_main() {
        let n = N(4);
        let v: &dyn View = &n;
        let r: u32 = read(v);
        println!("{r} {} {}", known(v), v.id());
        println!("{} {}", show(v), v.id());
        let w = v;
        let k = known(w);
        println!("{k} {}", w.id());
        let b: Box<dyn View> = Box::new(N(7));
        println!("{}", b.id());
        println!("{}", boxed(b));
        let all: Vec<Box<dyn View>> = vec![Box::new(N(1)), Box::new(N(2))];
        for x in &all {
            let y = &**x;
            println!("{} {}", known(y), y.id());
        }
        for x in all {
            let i = x.id();
            println!("{i} {}", boxed(x));
        }
    }
}

fn main() {
    kept_by_its_reference::module_main();
    through_a_supertrait::module_main();
    one_argument::module_main();
    with_a_lifetime::module_main();
    swapped::module_main();
    supertrait::module_main();
}
