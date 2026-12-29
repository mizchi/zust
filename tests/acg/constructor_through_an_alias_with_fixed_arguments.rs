// `One::new(x)` of `type One<R> = Rows<R, Vec<R>>`: the alias gives the struct's other arguments.

mod bounded {
    use std::marker::PhantomData;
    #[derive(Debug)]
    struct Rows<R, P> {
        r: R,
        p: PhantomData<P>,
    }
    type One<R> = Rows<R, Vec<R>>;
    trait Nm {
        fn nm() -> &'static str;
    }
    impl<T> Nm for Vec<T> {
        fn nm() -> &'static str {
            "vec"
        }
    }
    impl Nm for u8 {
        fn nm() -> &'static str {
            "u8"
        }
    }
    impl<R, P: Nm> Rows<R, P> {
        fn new(r: R) -> One<R> {
            println!("{}", P::nm());
            Rows { r, p: PhantomData }
        }
        fn nm(_r: &R) -> &'static str {
            P::nm()
        }
    }
    pub fn module_main() {
        let x = One::new(3u8);
        println!("{} {}", x.r, One::nm(&x.r));
    }
}

mod defaulted {
    trait Tr {
        type O: Copy + std::fmt::Debug;
        fn o(&self) -> Self::O;
    }
    impl Tr for u8 {
        type O = u16;
        fn o(&self) -> u16 {
            7
        }
    }
    struct Inc<R, O = <R as Tr>::O>
    where
        R: Tr<O = O>,
    {
        r: R,
        o: O,
    }
    trait Pg<R, O = <R as Tr>::O>
    where
        R: Tr<O = O>,
    {
        fn h(&self) -> &R;
    }
    impl<R, O> Pg<R, O> for Inc<R, O>
    where
        R: Tr<O = O>,
    {
        fn h(&self) -> &R {
            &self.r
        }
    }
    struct Rows<R, P, O = <R as Tr>::O>
    where
        P: Pg<R, O>,
        R: Tr<O = O>,
    {
        p: P,
        r: R,
        o: O,
    }
    type One<R, O = <R as Tr>::O> = Rows<R, Inc<R, O>, O>;
    impl<R: Clone, P, O: Copy> Rows<R, P, O>
    where
        P: Pg<R, O>,
        R: Tr<O = O>,
    {
        fn new(p: Inc<R, O>) -> One<R, O> {
            let (r, o) = (p.h().clone(), p.o);
            Rows { p, r, o }
        }
    }
    pub fn module_main() {
        let x = One::new(Inc { r: 3u8, o: 4u16 });
        println!("{} {} {}", x.r, x.o, x.p.h());
    }
}

mod in_a_generic_fn {
    trait Tr {
        type O: Copy + std::fmt::Debug;
        fn o(&self) -> Self::O;
    }
    impl Tr for u8 {
        type O = u16;
        fn o(&self) -> u16 {
            7
        }
    }
    struct Inc<R, O = <R as Tr>::O>
    where
        R: Tr<O = O>,
    {
        r: R,
        o: O,
    }
    trait Pg<R, O = <R as Tr>::O>
    where
        R: Tr<O = O>,
    {
        fn h(&self) -> &R;
    }
    impl<R, O> Pg<R, O> for Inc<R, O>
    where
        R: Tr<O = O>,
    {
        fn h(&self) -> &R {
            &self.r
        }
    }
    struct Rows<R, P, O = <R as Tr>::O>
    where
        P: Pg<R, O>,
        R: Tr<O = O>,
    {
        p: P,
        r: R,
        o: O,
    }
    type One<R, O = <R as Tr>::O> = Rows<R, Inc<R, O>, O>;
    impl<R: Clone, P, O: Copy> Rows<R, P, O>
    where
        P: Pg<R, O>,
        R: Tr<O = O>,
    {
        fn new(p: Inc<R, O>) -> One<R, O> {
            let (r, o) = (p.h().clone(), p.o);
            Rows { p, r, o }
        }
    }
    fn mk<R: Clone + Tr<O = O>, O: Copy>(i: Inc<R, O>) -> One<R, O> {
        One::new(i)
    }
    pub fn module_main() {
        let x = mk(Inc { r: 3u8, o: 4u16 });
        println!("{} {} {}", x.r, x.o, x.p.h());
    }
}

mod unbounded {
    use std::marker::PhantomData;
    #[derive(Debug)]
    struct Rows<R, P> {
        r: R,
        p: PhantomData<P>,
    }
    type One<R> = Rows<R, Vec<R>>;
    impl<R, P> Rows<R, P> {
        fn new(r: R) -> One<R> {
            Rows { r, p: PhantomData }
        }
    }
    pub fn module_main() {
        let x = One::new(3u8);
        println!("{}", x.r);
    }
}

mod program_rows {
    use std::fmt::Debug;
    trait Off: Copy + Debug + Default {}
    impl Off for usize {}
    trait Reader: Clone + Debug {
        type Offset: Off;
        fn is_empty(&self) -> bool;
        fn u8(&mut self) -> Result<u8, String>;
        fn len(&self) -> Self::Offset;
    }
    #[derive(Clone, Debug)]
    struct Sl<'a>(&'a [u8]);
    impl<'a> Reader for Sl<'a> {
        type Offset = usize;
        fn is_empty(&self) -> bool {
            self.0.is_empty()
        }
        fn len(&self) -> usize {
            self.0.len()
        }
        fn u8(&mut self) -> Result<u8, String> {
            let (a, b) = self.0.split_first().ok_or("eof".to_string())?;
            self.0 = b;
            Ok(*a)
        }
    }
    #[derive(Clone, Debug)]
    struct Header<R, Offset = <R as Reader>::Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        buf: R,
        off: Offset,
    }
    #[derive(Clone, Copy, Debug)]
    enum Ins<R, Offset = <R as Reader>::Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        A(u8),
        B(R),
        C(Offset),
    }
    impl<R, Offset> Ins<R, Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        fn parse(h: &Header<R>, input: &mut R) -> Result<Ins<R>, String> {
            let b = input.u8()?;
            Ok(match b {
                0 => Ins::B(h.buf.clone()),
                1 => Ins::C(h.off),
                n => Ins::A(n),
            })
        }
    }
    #[derive(Clone, Debug)]
    struct Inss<R: Reader> {
        input: R,
    }
    impl<R: Reader> Inss<R> {
        fn next(&mut self, h: &Header<R>) -> Result<Option<Ins<R>>, String> {
            if self.input.is_empty() {
                return Ok(None);
            }
            match Ins::parse(h, &mut self.input) {
                Ok(i) => Ok(Some(i)),
                Err(e) => Err(e),
            }
        }
    }
    trait Program<R, Offset = <R as Reader>::Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        fn header(&self) -> &Header<R, Offset>;
        fn add(&mut self, n: u8);
    }
    #[derive(Clone, Debug)]
    struct Inc<R, Offset = <R as Reader>::Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        header: Header<R, Offset>,
        n: u8,
    }
    impl<R, Offset> Program<R, Offset> for Inc<R, Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        fn header(&self) -> &Header<R, Offset> {
            &self.header
        }
        fn add(&mut self, n: u8) {
            self.n += n;
        }
    }
    impl<'p, R, Offset> Program<R, Offset> for &'p Comp<R, Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        fn header(&self) -> &Header<R, Offset> {
            &self.header
        }
        fn add(&mut self, _: u8) {}
    }
    #[derive(Clone, Debug)]
    struct Comp<R, Offset = <R as Reader>::Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        header: Header<R, Offset>,
    }
    #[derive(Clone, Copy, Debug, Default)]
    struct Row {
        a: u64,
        end: bool,
    }
    impl Row {
        fn new<R: Reader>(_h: &Header<R>) -> Self {
            Row { a: 0, end: false }
        }
        fn reset<R: Reader>(&mut self, _h: &Header<R>) {
            if self.end {
                self.a = 0;
                self.end = false;
            }
        }
        fn exec<R, P>(&mut self, i: Ins<R>, p: &mut P) -> Result<bool, String>
        where
            P: Program<R>,
            R: Reader,
        {
            Ok(match i {
                Ins::A(n) => {
                    self.a += n as u64;
                    p.add(n);
                    n > 5
                }
                Ins::B(_) => {
                    self.end = true;
                    true
                }
                Ins::C(_) => false,
            })
        }
    }
    struct Rows<R, P, Offset = <R as Reader>::Offset>
    where
        P: Program<R, Offset>,
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        program: P,
        row: Row,
        ins: Inss<R>,
    }
    type OneShot<R, Offset = <R as Reader>::Offset> = Rows<R, Inc<R, Offset>, Offset>;
    type Resumed<'p, R, Offset = <R as Reader>::Offset> = Rows<R, &'p Comp<R, Offset>, Offset>;
    impl<R, P, Offset> Rows<R, P, Offset>
    where
        P: Program<R, Offset>,
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        fn new(program: Inc<R, Offset>) -> OneShot<R, Offset> {
            let row = Row::new(program.header());
            let ins = Inss {
                input: program.header().buf.clone(),
            };
            Rows { program, row, ins }
        }
        fn resume<'p>(program: &'p Comp<R, Offset>, s: &Inss<R>) -> Resumed<'p, R, Offset> {
            let row = Row::new(program.header());
            let ins = s.clone();
            Rows { program, row, ins }
        }
        fn header(&self) -> &Header<R, Offset> {
            self.program.header()
        }
        fn next_row(&mut self) -> Result<Option<(&Header<R, Offset>, &Row)>, String> {
            self.row.reset(self.program.header());
            loop {
                match self.ins.next(self.program.header()) {
                    Err(e) => return Err(e),
                    Ok(None) => return Ok(None),
                    Ok(Some(i)) => {
                        if self.row.exec(i, &mut self.program)? {
                            return Ok(Some((self.header(), &self.row)));
                        }
                    }
                }
            }
        }
    }
    impl<R, Offset> Inc<R, Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        fn rows(self) -> OneShot<R, Offset> {
            OneShot::new(self)
        }
    }
    impl<R, Offset> Comp<R, Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Off,
    {
        fn rows<'p>(&'p self, s: &Inss<R>) -> Resumed<'p, R, Offset> {
            Resumed::resume(self, s)
        }
    }
    pub fn module_main() {
        let d = vec![3u8, 9, 1, 0, 2, 7];
        let h = Header { buf: Sl(&d), off: 4 };
        let mut r = Inc {
            header: h.clone(),
            n: 1,
        }
        .rows();
        while let Ok(Some((h, row))) = r.next_row() {
            println!("{} {:?}", h.buf.len(), row);
        }
        println!("{}", r.program.n);
        let c = Comp { header: h };
        let mut r = c.rows(&Inss { input: Sl(&d[1..]) });
        while let Ok(Some((h, row))) = r.next_row() {
            println!("{} {:?}", h.off, row);
        }
    }
}

fn main() {
    bounded::module_main();
    defaulted::module_main();
    in_a_generic_fn::module_main();
    unbounded::module_main();
    program_rows::module_main();
}
