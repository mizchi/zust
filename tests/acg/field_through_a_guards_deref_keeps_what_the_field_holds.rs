// A `&'a [u8]` field reached through a guard's Deref (`&ctx.input[1..]` of `ctx: &mut Guard<'a, 'b, W>`): the borrow is
// of what the field holds, not of the guard, which can be used again.

mod from_ref {
    use std::fmt::{self, Write};
    use std::ops::{Deref, DerefMut};

    struct Ctx<'a, W> {
        input: &'a [u8],
        out: W,
        source_name: Option<&'a str>,
    }

    impl<'a, W: Write> Write for Ctx<'a, W> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.out.write_str(s)
        }
    }

    impl<'a, W: Write> Ctx<'a, W> {
        fn set_source_name(&mut self, start: usize, end: usize) {
            self.source_name = std::str::from_utf8(&self.input[start..end]).ok();
        }
    }

    struct Guard<'a, 'b, W: 'a>(&'b mut Ctx<'a, W>)
    where
        'a: 'b;

    impl<'a, 'b, W: 'a> Deref for Guard<'a, 'b, W> {
        type Target = Ctx<'a, W>;
        fn deref(&self) -> &Self::Target {
            self.0
        }
    }

    impl<'a, 'b, W: 'a> DerefMut for Guard<'a, 'b, W> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            self.0
        }
    }

    fn begin<'a, 'b, W>(ctx: &'b mut Ctx<'a, W>) -> Guard<'a, 'b, W> {
        Guard(ctx)
    }

    fn name<'a, 'c, W: Write + 'a>(ctx: &'c mut Ctx<'a, W>) -> fmt::Result {
        let ctx = &mut begin(ctx);
        let ident = std::slice::from_ref(&ctx.input[1]);
        let s = String::from_utf8_lossy(ident);
        ctx.set_source_name(1, 3);
        write!(ctx, "<{}>", s)?;
        if let Some(n) = ctx.source_name {
            write!(ctx, "{}", n)?;
        }
        let t = std::str::from_utf8(&ctx.input[0..2]).map_err(|_| fmt::Error)?;
        ctx.write_str(t)?;
        Ok(())
    }

    pub fn module_main() {
        let mut c = Ctx {
            input: b"abcd",
            out: String::new(),
            source_name: None,
        };
        name(&mut c).unwrap();
        println!("{}", c.out);
    }
}

mod reborrow {
    use std::fmt::{self, Write};
    use std::ops::{Deref, DerefMut};

    struct Ctx<'a, W> {
        input: &'a [u8],
        out: W,
        source_name: Option<&'a str>,
    }

    impl<'a, W: Write> Write for Ctx<'a, W> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.out.write_str(s)
        }
    }

    impl<'a, W: Write> Ctx<'a, W> {
        fn set_source_name(&mut self, start: usize, end: usize) {
            self.source_name = std::str::from_utf8(&self.input[start..end]).ok();
        }
    }

    struct Guard<'a, 'b, W: 'a>(&'b mut Ctx<'a, W>)
    where
        'a: 'b;

    impl<'a, 'b, W: 'a> Deref for Guard<'a, 'b, W> {
        type Target = Ctx<'a, W>;
        fn deref(&self) -> &Self::Target {
            self.0
        }
    }

    impl<'a, 'b, W: 'a> DerefMut for Guard<'a, 'b, W> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            self.0
        }
    }

    fn begin<'a, 'b, W>(ctx: &'b mut Ctx<'a, W>) -> Guard<'a, 'b, W> {
        Guard(ctx)
    }

    fn name<'a, 'c, W: Write + 'a>(ctx: &'c mut Ctx<'a, W>) -> fmt::Result {
        let ctx = &mut begin(ctx);
        let ident = &*ctx.input;
        let s = String::from_utf8_lossy(ident);
        ctx.set_source_name(1, 3);
        write!(ctx, "<{}>", s)?;
        if let Some(n) = ctx.source_name {
            write!(ctx, "{}", n)?;
        }
        let t = std::str::from_utf8(&ctx.input[0..2]).map_err(|_| fmt::Error)?;
        ctx.write_str(t)?;
        Ok(())
    }

    pub fn module_main() {
        let mut c = Ctx {
            input: b"abcd",
            out: String::new(),
            source_name: None,
        };
        name(&mut c).unwrap();
        println!("{}", c.out);
    }
}

mod slice_get {
    use std::fmt::{self, Write};
    use std::ops::{Deref, DerefMut};

    struct Ctx<'a, W> {
        input: &'a [u8],
        out: W,
        source_name: Option<&'a str>,
    }

    impl<'a, W: Write> Write for Ctx<'a, W> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.out.write_str(s)
        }
    }

    impl<'a, W: Write> Ctx<'a, W> {
        fn set_source_name(&mut self, start: usize, end: usize) {
            self.source_name = std::str::from_utf8(&self.input[start..end]).ok();
        }
    }

    struct Guard<'a, 'b, W: 'a>(&'b mut Ctx<'a, W>)
    where
        'a: 'b;

    impl<'a, 'b, W: 'a> Deref for Guard<'a, 'b, W> {
        type Target = Ctx<'a, W>;
        fn deref(&self) -> &Self::Target {
            self.0
        }
    }

    impl<'a, 'b, W: 'a> DerefMut for Guard<'a, 'b, W> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            self.0
        }
    }

    fn begin<'a, 'b, W>(ctx: &'b mut Ctx<'a, W>) -> Guard<'a, 'b, W> {
        Guard(ctx)
    }

    fn name<'a, 'c, W: Write + 'a>(ctx: &'c mut Ctx<'a, W>) -> fmt::Result {
        let ctx = &mut begin(ctx);
        let ident = ctx.input.get(1..3).unwrap();
        let s = String::from_utf8_lossy(ident);
        ctx.set_source_name(1, 3);
        write!(ctx, "<{}>", s)?;
        if let Some(n) = ctx.source_name {
            write!(ctx, "{}", n)?;
        }
        let t = std::str::from_utf8(&ctx.input[0..2]).map_err(|_| fmt::Error)?;
        ctx.write_str(t)?;
        Ok(())
    }

    pub fn module_main() {
        let mut c = Ctx {
            input: b"abcd",
            out: String::new(),
            source_name: None,
        };
        name(&mut c).unwrap();
        println!("{}", c.out);
    }
}

mod copied {
    use std::fmt::{self, Write};
    use std::ops::{Deref, DerefMut};

    struct Ctx<'a, W> {
        input: &'a [u8],
        out: W,
        source_name: Option<&'a str>,
    }

    impl<'a, W: Write> Write for Ctx<'a, W> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.out.write_str(s)
        }
    }

    impl<'a, W: Write> Ctx<'a, W> {
        fn set_source_name(&mut self, start: usize, end: usize) {
            self.source_name = std::str::from_utf8(&self.input[start..end]).ok();
        }
    }

    struct Guard<'a, 'b, W: 'a>(&'b mut Ctx<'a, W>)
    where
        'a: 'b;

    impl<'a, 'b, W: 'a> Deref for Guard<'a, 'b, W> {
        type Target = Ctx<'a, W>;
        fn deref(&self) -> &Self::Target {
            self.0
        }
    }

    impl<'a, 'b, W: 'a> DerefMut for Guard<'a, 'b, W> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            self.0
        }
    }

    fn begin<'a, 'b, W>(ctx: &'b mut Ctx<'a, W>) -> Guard<'a, 'b, W> {
        Guard(ctx)
    }

    fn name<'a, 'c, W: Write + 'a>(ctx: &'c mut Ctx<'a, W>) -> fmt::Result {
        let ctx = &mut begin(ctx);
        let ident = ctx.input;
        let s = String::from_utf8_lossy(ident);
        ctx.set_source_name(1, 3);
        write!(ctx, "<{}>", s)?;
        if let Some(n) = ctx.source_name {
            write!(ctx, "{}", n)?;
        }
        let t = std::str::from_utf8(&ctx.input[0..2]).map_err(|_| fmt::Error)?;
        ctx.write_str(t)?;
        Ok(())
    }

    pub fn module_main() {
        let mut c = Ctx {
            input: b"abcd",
            out: String::new(),
            source_name: None,
        };
        name(&mut c).unwrap();
        println!("{}", c.out);
    }
}

mod range {
    use std::fmt::{self, Write};
    use std::ops::{Deref, DerefMut};

    struct Ctx<'a, W> {
        input: &'a [u8],
        out: W,
        source_name: Option<&'a str>,
    }

    impl<'a, W: Write> Write for Ctx<'a, W> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.out.write_str(s)
        }
    }

    impl<'a, W: Write> Ctx<'a, W> {
        fn set_source_name(&mut self, start: usize, end: usize) {
            self.source_name = std::str::from_utf8(&self.input[start..end]).ok();
        }
    }

    struct Guard<'a, 'b, W: 'a>(&'b mut Ctx<'a, W>)
    where
        'a: 'b;

    impl<'a, 'b, W: 'a> Deref for Guard<'a, 'b, W> {
        type Target = Ctx<'a, W>;
        fn deref(&self) -> &Self::Target {
            self.0
        }
    }

    impl<'a, 'b, W: 'a> DerefMut for Guard<'a, 'b, W> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            self.0
        }
    }

    fn begin<'a, 'b, W>(ctx: &'b mut Ctx<'a, W>) -> Guard<'a, 'b, W> {
        Guard(ctx)
    }

    fn name<'a, 'c, W: Write + 'a>(ctx: &'c mut Ctx<'a, W>) -> fmt::Result {
        let mut g = begin(ctx);
        let ident = &g.input[1..3];
        let ctx = &mut g;
        let s = String::from_utf8_lossy(ident);
        ctx.set_source_name(1, 3);
        write!(ctx, "<{}>", s)?;
        if let Some(n) = ctx.source_name {
            write!(ctx, "{}", n)?;
        }
        let t = std::str::from_utf8(&ctx.input[0..2]).map_err(|_| fmt::Error)?;
        ctx.write_str(t)?;
        Ok(())
    }

    pub fn module_main() {
        let mut c = Ctx {
            input: b"abcd",
            out: String::new(),
            source_name: None,
        };
        name(&mut c).unwrap();
        println!("{}", c.out);
    }
}

mod element {
    use std::fmt::{self, Write};
    use std::ops::{Deref, DerefMut};

    struct Ctx<'a, W> {
        input: &'a [u8],
        out: W,
        source_name: Option<&'a str>,
    }

    impl<'a, W: Write> Write for Ctx<'a, W> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.out.write_str(s)
        }
    }

    impl<'a, W: Write> Ctx<'a, W> {
        fn set_source_name(&mut self, start: usize, end: usize) {
            self.source_name = std::str::from_utf8(&self.input[start..end]).ok();
        }
    }

    struct Guard<'a, 'b, W: 'a>(&'b mut Ctx<'a, W>)
    where
        'a: 'b;

    impl<'a, 'b, W: 'a> Deref for Guard<'a, 'b, W> {
        type Target = Ctx<'a, W>;
        fn deref(&self) -> &Self::Target {
            self.0
        }
    }

    impl<'a, 'b, W: 'a> DerefMut for Guard<'a, 'b, W> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            self.0
        }
    }

    fn begin<'a, 'b, W>(ctx: &'b mut Ctx<'a, W>) -> Guard<'a, 'b, W> {
        Guard(ctx)
    }

    fn name<'a, 'c, W: Write + 'a>(ctx: &'c mut Ctx<'a, W>) -> fmt::Result {
        let mut g = begin(ctx);
        let ident = &g.input[1];
        let ident = std::slice::from_ref(ident);
        let ctx = &mut g;
        let s = String::from_utf8_lossy(ident);
        ctx.set_source_name(1, 3);
        write!(ctx, "<{}>", s)?;
        if let Some(n) = ctx.source_name {
            write!(ctx, "{}", n)?;
        }
        let t = std::str::from_utf8(&ctx.input[0..2]).map_err(|_| fmt::Error)?;
        ctx.write_str(t)?;
        Ok(())
    }

    pub fn module_main() {
        let mut c = Ctx {
            input: b"abcd",
            out: String::new(),
            source_name: None,
        };
        name(&mut c).unwrap();
        println!("{}", c.out);
    }
}

mod dyn_items {
    #[derive(Debug)]
    enum Type {
        R(u8),
        L(u8),
        O,
    }

    trait Inner<'a, W: 'a> {
        fn show(&'a self, w: &mut W);
        fn downcast_to_type(&self) -> Option<&Type> {
            None
        }
    }

    impl<'a, W: 'a + std::fmt::Write> Inner<'a, W> for Type {
        fn show(&'a self, w: &mut W) {
            write!(w, "{self:?}").unwrap();
        }
        fn downcast_to_type(&self) -> Option<&Type> {
            Some(self)
        }
    }

    struct Ctx<'a, W: 'a> {
        inner: Vec<&'a dyn Inner<'a, W>>,
        w: W,
    }

    struct Guard<'a, 'b, W: 'a>(&'b mut Ctx<'a, W>);

    impl<'a, 'b, W: 'a> std::ops::Deref for Guard<'a, 'b, W> {
        type Target = Ctx<'a, W>;
        fn deref(&self) -> &Self::Target {
            self.0
        }
    }

    impl<'a, 'b, W: 'a> std::ops::DerefMut for Guard<'a, 'b, W> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            self.0
        }
    }

    fn run<'a, 'c, W: 'a + std::fmt::Write>(ctx: &'c mut Ctx<'a, W>) -> Option<u8> {
        let ctx = &mut Guard(ctx);
        let mut n = 0;
        while let Some(v) = ctx.inner.last().and_then(|ty| ty.downcast_to_type()) {
            match v {
                Type::R(k) => {
                    n += k;
                    ctx.inner.pop().unwrap();
                }
                Type::L(_) => return None,
                _ => break,
            }
        }
        Some(n)
    }

    pub fn module_main() {
        let ts = [Type::O, Type::R(3), Type::R(4)];
        let mut c: Ctx<String> = Ctx {
            inner: vec![],
            w: String::new(),
        };
        for t in &ts {
            c.inner.push(t);
        }
        println!("{:?} {}", run(&mut c), c.inner.len());
        let l = Type::L(1);
        c.inner.push(&l);
        println!("{:?} {}", run(&mut c), c.inner.len());
        l.show(&mut c.w);
        println!("{}", c.w);
    }
}

mod call_result {
    use std::ops::Deref;
    struct Mm(Vec<u8>);
    impl Deref for Mm {
        type Target = [u8];
        fn deref(&self) -> &[u8] {
            &self.0
        }
    }
    struct Ar {
        v: Vec<Mm>,
    }
    impl Ar {
        fn alloc(&self, i: usize) -> &mut Mm {
            Box::leak(Box::new(Mm(self.v[i].0.clone())))
        }
        fn get(&self) -> &Mm {
            &self.v[0]
        }
    }
    fn f1<'a>(ar: &'a Ar) -> &'a [u8] {
        let map = &**ar.alloc(0);
        map
    }
    fn f2<'a>(ar: &'a Ar) -> Option<&'a [u8]> {
        let map = &**ar.alloc(0);
        Some(map)
    }
    fn f3<'a>(ar: &'a Ar) -> Option<&'a [u8]> {
        let map = &**ar.get();
        Some(map)
    }
    fn f4<'a>(ar: &'a Ar) -> Option<&'a [u8]> {
        let m = ar.alloc(0);
        let map = &**m;
        Some(map)
    }
    pub fn module_main() {
        let ar = Ar {
            v: vec![Mm(vec![1, 2, 3])],
        };
        println!("{:?} {:?} {:?} {:?}", f1(&ar), f2(&ar), f3(&ar), f4(&ar));
    }
}

fn main() {
    from_ref::module_main();
    reborrow::module_main();
    slice_get::module_main();
    copied::module_main();
    range::module_main();
    element::module_main();
    dyn_items::module_main();
    call_result::module_main();
}
