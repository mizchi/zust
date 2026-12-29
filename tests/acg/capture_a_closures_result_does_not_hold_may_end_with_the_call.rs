// A closure passed to a call borrows its captures for the call only, where its result cannot hold them: a capture passed
// to a fn or a method whose result names other lifetimes, one used by a nested closure the call consumes, a field read by
// value.

mod passed_to_a_fn {
    #[derive(Debug)]
    struct Rd<'a>(&'a [u8]);
    struct File<'d> {
        data: &'d [u8],
    }
    fn load<'i>(n: usize, file: &File<'i>, _e: bool) -> Result<Rd<'i>, String> {
        file.data.get(n..).map(Rd).ok_or("no".to_string())
    }
    #[derive(Debug)]
    struct Dw<R> {
        a: R,
        b: R,
    }
    impl<T> Dw<T> {
        fn load<F, E>(mut f: F) -> Result<Self, E>
        where
            F: FnMut(usize) -> Result<T, E>,
        {
            Ok(Dw { a: f(0)?, b: f(1)? })
        }
    }
    fn new<'a>(map: &'a [u8]) -> Result<Dw<Rd<'a>>, String> {
        let object = File { data: map };
        let dsym = if map.len() > 2 {
            Some(File { data: &map[1..] })
        } else {
            None
        };
        let dobj = dsym.as_ref().unwrap_or(&object);
        let e = dobj.data.len() > 1;
        let d = Dw::load(|id| load(id, dobj, e))?;
        Ok(d)
    }
    pub fn module_main() {
        println!("{:?} {:?}", new(&[1, 2, 3]), new(&[1, 2]));
    }
}

mod behind_an_alias {
    type Error = Box<dyn std::error::Error>;
    type Res<T> = std::result::Result<T, Error>;
    #[derive(Debug)]
    struct Rd<'a>(&'a [u8]);
    struct File<'d> {
        data: &'d [u8],
    }
    fn load<'i>(n: usize, file: &File<'i>) -> Res<Rd<'i>> {
        file.data.get(n..).map(Rd).ok_or("no".into())
    }
    #[derive(Debug)]
    struct Dw<R> {
        a: R,
        b: R,
    }
    impl<T> Dw<T> {
        fn load<F, E>(mut f: F) -> Result<Self, E>
        where
            F: FnMut(usize) -> Result<T, E>,
        {
            Ok(Dw { a: f(0)?, b: f(1)? })
        }
    }
    fn new<'a>(map: &'a [u8]) -> Res<Dw<Rd<'a>>> {
        let object = File { data: map };
        let dobj = Some(&object).unwrap_or(&object);
        let d = Dw::load(|id| load(id, dobj))?;
        Ok(d)
    }
    pub fn module_main() {
        println!("{:?} {:?}", new(&[1, 2, 3]).unwrap(), new(&[1, 2]).unwrap());
    }
}

mod passed_twice {
    type Error = Box<dyn std::error::Error>;
    type Res<T> = std::result::Result<T, Error>;
    #[derive(Debug, Clone, Copy)]
    enum En {
        L,
        B,
    }
    #[derive(Debug)]
    struct Es<'a, E> {
        s: &'a [u8],
        e: E,
    }
    #[derive(Debug)]
    struct Rr<R, T> {
        r: R,
        t: T,
    }
    #[derive(Debug)]
    struct Map(u8);
    type Rd<'a> = Rr<Es<'a, En>, &'a Map>;
    enum File<'d, R = &'d [u8]> {
        A(R),
        B(&'d [u8]),
    }
    impl<'d> File<'d> {
        fn d(&self) -> &'d [u8] {
            match self {
                File::A(d) => d,
                File::B(d) => d,
            }
        }
        fn little(&self) -> bool {
            self.d().len() > 1
        }
    }
    fn load<'i>(n: Option<&'static str>, file: &File<'i>, e: En, m: &'i Map) -> Res<Rd<'i>> {
        let n = n.map_or(0, |x| x.len());
        Ok(Rr {
            r: Es {
                s: file.d().get(n..).ok_or("no")?,
                e,
            },
            t: m,
        })
    }
    #[derive(Debug)]
    struct Dw<R> {
        a: R,
        b: R,
    }
    #[derive(Clone, Copy)]
    struct Id(u8);
    impl Id {
        fn name(self) -> &'static str {
            if self.0 > 0 {
                "a"
            } else {
                ""
            }
        }
    }
    impl<T> Dw<T> {
        fn load<F, E>(mut f: F) -> std::result::Result<Self, E>
        where
            F: FnMut(Id) -> std::result::Result<T, E>,
        {
            Ok(Dw {
                a: f(Id(0))?,
                b: f(Id(1))?,
            })
        }
        fn sup<F, E>(&mut self, mut f: F) -> std::result::Result<(), E>
        where
            F: FnMut(Id) -> std::result::Result<T, E>,
        {
            self.b = f(Id(1))?;
            Ok(())
        }
    }
    fn new<'a>(map: &'a [u8], m: &'a Map) -> Res<Dw<Rd<'a>>> {
        let object = File::A(map);
        let sup = if map.len() > 3 { Some(File::B(&map[2..])) } else { None };
        let dsym = if map.len() > 2 { Some(File::B(&map[1..])) } else { None };
        let dobj = dsym.as_ref().unwrap_or(&object);
        let e = if dobj.little() { En::L } else { En::B };
        let mut d = Dw::load(|id| load(Some(id.name()), dobj, e, m))?;
        if let Some(sup) = &sup {
            d.sup(|id| load(Some(id.name()), sup, e, m))?;
        }
        Ok(d)
    }
    pub fn module_main() {
        let m = Map(1);
        println!(
            "{:?}\n{:?}\n{:?}",
            new(&[1, 2, 3], &m),
            new(&[1, 2], &m),
            new(&[1, 2, 3, 4], &m)
        );
    }
}

mod called_at_once {
    struct D<R> {
        r: Vec<R>,
    }
    impl<R: Clone> D<R> {
        fn mk(&mut self, p: &D<R>) {
            self.r = p.r.clone();
        }
    }
    struct L<R> {
        p: D<R>,
        id: u8,
    }
    fn f<'a>(o: &'a str) -> Option<D<&'a str>> {
        let l = L {
            p: D { r: vec![&o[1..]] },
            id: 3,
        };
        let r = (|| {
            let mut d = D { r: vec![o] };
            if l.id > 9 {
                return None;
            }
            d.mk(&l.p);
            Some(d)
        })();
        r
    }
    pub fn module_main() {
        println!("{:?}", f("kl").map(|d| d.r));
    }
}

mod path_opened {
    use std::fs::File;
    use std::path::PathBuf;
    fn f<'a>(o: &'a str, n: &str) -> Result<Option<&'a str>, String> {
        let mut path = PathBuf::new();
        path.push(n);
        let r = (|| {
            let _f = File::open(&path).ok()?;
            Some(&o[1..])
        })();
        Ok(r)
    }
    pub fn module_main() {
        println!("{:?} {:?}", f("kl", "/nonexistent-zz"), f("kl", "/"));
    }
}

mod immediate_call {
    use std::sync::Arc;
    type Error = Box<dyn std::error::Error>;
    type Res<T> = Result<T, Error>;
    #[derive(Clone, Debug)]
    struct Rd<'a>(&'a [u8]);
    struct File<'d> {
        data: &'d [u8],
    }
    fn parse<'d>(d: &'d [u8]) -> Res<File<'d>> {
        Ok(File { data: d })
    }
    fn load<'i>(n: usize, file: &File<'i>, _e: bool, ar: &'i Ar) -> Res<Rd<'i>> {
        if n > 90 {
            return Ok(Rd(ar.alloc(1)));
        }
        file.data.get(n..).map(Rd).ok_or_else(|| "no".into())
    }
    #[derive(Debug, Clone)]
    struct Dw<R> {
        a: R,
        b: R,
    }
    #[derive(Clone)]
    struct Hd<R> {
        r: R,
        n: usize,
    }
    struct Un<R> {
        h: Hd<R>,
        id: Option<u64>,
    }
    struct It<R> {
        r: Option<R>,
    }
    impl<R: Clone> It<R> {
        fn next(&mut self) -> Result<Option<Hd<R>>, String> {
            Ok(self.r.take().map(|r| Hd { r, n: 1 }))
        }
    }
    impl<T> Dw<T> {
        fn load<F, E>(mut f: F) -> Result<Self, E>
        where
            F: FnMut(usize) -> Result<T, E>,
        {
            Ok(Dw { a: f(0)?, b: f(1)? })
        }
    }
    impl<R: Clone> Dw<R> {
        fn units(&self) -> It<R> {
            It {
                r: Some(self.a.clone()),
            }
        }
        fn unit(&self, h: Hd<R>) -> Result<Un<R>, String> {
            Ok(Un {
                id: Some(h.n as u64),
                h,
            })
        }
        fn make(&mut self, p: &Dw<R>) {
            self.b = p.b.clone();
        }
    }
    struct Ar {
        v: Vec<u8>,
    }
    impl Ar {
        fn alloc(&self, _k: u8) -> &mut Vec<u8> {
            Box::leak(Box::new(self.v.clone()))
        }
    }
    struct Ld<R> {
        id: u64,
        parent: Arc<Dw<R>>,
        path: Option<R>,
    }
    struct Lo<'a> {
        x: Rd<'a>,
    }
    impl<'a> Lo<'a> {
        fn ldwo(&self, l: Ld<Rd<'a>>, ar: &'a Ar) -> Res<Option<Arc<Dw<Rd<'a>>>>> {
            if self.x.0.len() > 50 {
                return Ok(None);
            }
            let mut path = std::path::PathBuf::new();
            let Some(p) = l.path.as_ref() else { return Ok(None) };
            path.push(p.0.len().to_string());
            let dwo = (|| {
                let n = std::fs::metadata(&path).map_or(4, |_| 5);
                let m = ar.alloc(n as u8);
                let o = parse(&**m).ok()?;
                let e = o.data.len() > 1;
                let mut d = Dw::load(|id| load(id, &o, e, ar)).ok()?;
                let h = d.units().next().ok()??;
                let u = d.unit(h).ok()?;
                if u.id != Some(l.id) || u.h.n != 1 {
                    return None;
                }
                d.make(&l.parent);
                Some(Arc::new(d))
            })();
            Ok(dwo)
        }
    }
    pub fn module_main() {
        let ar = Ar { v: vec![1, 2, 3] };
        let b = [9u8, 8];
        let l = Ld {
            id: 1,
            parent: Arc::new(Dw {
                a: Rd(&b),
                b: Rd(&b[1..]),
            }),
            path: Some(Rd(&b)),
        };
        println!("{:?}", Lo { x: Rd(&b) }.ldwo(l, &ar).unwrap());
    }
}

mod loaders {
    use std::cell::RefCell;
    #[derive(Clone, Copy, Debug)]
    struct Slice<'a> {
        s: &'a [u8],
        e: bool,
    }
    #[derive(Clone, Debug)]
    struct Rd<'a> {
        r: Slice<'a>,
        m: &'a Vec<u8>,
    }
    struct File<'d> {
        data: &'d [u8],
    }
    impl<'d> File<'d> {
        fn parse(data: &'d [u8]) -> Result<File<'d>, String> {
            Ok(File { data })
        }
        fn little(&self) -> bool {
            self.data.len() > 1
        }
        fn section<'f>(&'f self, n: &str) -> Option<Sec<'d, 'f>> {
            if n.len() < 9 {
                Some(Sec { f: self, i: 1 })
            } else {
                None
            }
        }
    }
    struct Sec<'d, 'f> {
        f: &'f File<'d>,
        i: usize,
    }
    impl<'d, 'f> Sec<'d, 'f> {
        fn data(&self) -> Result<&'d [u8], String> {
            Ok(&self.f.data[self.i..])
        }
    }
    struct Arena {
        v: Vec<u8>,
        _c: RefCell<u8>,
    }
    impl Arena {
        fn alloc(&self) -> &Vec<u8> {
            &self.v
        }
    }
    fn load_section<'i>(
        name: Option<&'static str>,
        file: &File<'i>,
        e: bool,
        arena: &'i Arena,
    ) -> Result<Rd<'i>, String> {
        let m = arena.alloc();
        let Some(name) = name else {
            return Ok(Rd {
                r: Slice { s: &[], e },
                m,
            });
        };
        let Some(s) = file.section(name) else {
            return Ok(Rd {
                r: Slice { s: &[], e },
                m,
            });
        };
        Ok(Rd {
            r: Slice { s: s.data()?, e },
            m,
        })
    }
    #[derive(Debug, Default)]
    struct Dwarf<R> {
        a: R,
        b: R,
    }
    #[derive(Clone, Copy)]
    enum Id {
        A,
        B,
    }
    impl Id {
        fn name(self) -> &'static str {
            match self {
                Id::A => "a",
                Id::B => "bbbbbbbbbbbbb",
            }
        }
    }
    impl<T> Dwarf<T> {
        fn load<F, E>(mut section: F) -> Result<Self, E>
        where
            F: FnMut(Id) -> Result<T, E>,
        {
            Ok(Dwarf {
                a: section(Id::A)?,
                b: section(Id::B)?,
            })
        }
        fn len(&self) -> usize {
            std::mem::size_of_val(&self.a) + std::mem::size_of_val(&self.b)
        }
    }
    struct Ctx<R> {
        d: std::sync::Arc<Dwarf<R>>,
    }
    impl<R> Ctx<R> {
        fn from_dwarf(d: Dwarf<R>) -> Result<Self, String> {
            Ok(Ctx {
                d: std::sync::Arc::new(d),
            })
        }
    }
    struct Obj<'a> {
        ctx: Ctx<Rd<'a>>,
        n: usize,
    }
    fn new<'a>(map: &'a [u8], arena: &'a Arena) -> Option<Obj<'a>> {
        let object = File::parse(map).ok()?;
        let e = object.little();
        let dwarf = Dwarf::load(|id| load_section(Some(id.name()), &object, e, arena)).ok()?;
        let ctx = Ctx::from_dwarf(dwarf).ok()?;
        Some(Obj {
            ctx,
            n: object.data.len(),
        })
    }
    fn new2<'a>(map: &'a [u8], arena: &'a Arena) -> Result<Obj<'a>, String> {
        let object = File::parse(map)?;
        let dsym = if map.len() > 2 {
            Some(File::parse(&map[1..])?)
        } else {
            None
        };
        let dobj = dsym.as_ref().unwrap_or(&object);
        let e = dobj.little();
        let dwarf = Dwarf::load(|id| load_section(Some(id.name()), dobj, e, arena))?;
        let ctx = Ctx::from_dwarf(dwarf)?;
        Ok(Obj {
            ctx,
            n: object.data.len(),
        })
    }
    fn new3<'a>(map: &'a [u8], arena: &'a Arena, n: String) -> Option<Obj<'a>> {
        let o = (|| {
            if n.len() > 5 {
                return None;
            }
            let object = File::parse(map).ok()?;
            let e = object.little();
            let dwarf = Dwarf::load(|id| load_section(Some(id.name()), &object, e, arena)).ok()?;
            Some(std::sync::Arc::new(dwarf))
        })();
        Some(Obj {
            ctx: Ctx { d: o? },
            n: n.len(),
        })
    }
    pub fn module_main() {
        let v = vec![1u8, 2, 3, 4];
        let a = Arena {
            v: vec![7, 8],
            _c: RefCell::new(0),
        };
        for o in [
            new(&v, &a).unwrap(),
            new2(&v, &a).unwrap(),
            new3(&v, &a, "ab".to_string()).unwrap(),
        ] {
            println!("{:?} {} {}", o.ctx.d, o.n, o.ctx.d.len());
        }
        println!("{}", new3(&v, &a, "abcdefg".to_string()).is_none());
    }
}

mod method_argument {
    use std::cell::RefCell;
    struct Stash {
        b: RefCell<Vec<Vec<u8>>>,
    }
    struct Object<'a> {
        d: &'a [u8],
        names: Vec<String>,
    }
    impl<'a> Object<'a> {
        fn section(&self, stash: &'a Stash, name: &str) -> Option<&'a [u8]> {
            stash.b.borrow_mut().push(vec![]);
            if self.names.iter().any(|n| n == name) {
                self.d.get(1..)
            } else {
                None
            }
        }
    }
    #[derive(Debug, Clone, Copy)]
    struct Es<'a>(&'a [u8]);
    #[derive(Clone, Copy)]
    struct Id(u8);
    impl Id {
        fn name(self) -> &'static str {
            if self.0 > 0 {
                "a"
            } else {
                "b"
            }
        }
        fn x(self) -> Option<&'static str> {
            None
        }
    }
    #[derive(Debug)]
    struct Dw<R> {
        a: R,
        b: R,
    }
    impl<T> Dw<T> {
        fn load<F, E>(mut f: F) -> std::result::Result<Self, E>
        where
            F: FnMut(Id) -> std::result::Result<T, E>,
        {
            Ok(Dw {
                a: f(Id(0))?,
                b: f(Id(1))?,
            })
        }
    }
    struct Cx<'a> {
        dw: Dw<Es<'a>>,
        object: Object<'a>,
    }
    impl<'data> Cx<'data> {
        fn new(stash: &'data Stash, object: Object<'data>) -> Option<Cx<'data>> {
            let mut sections = Dw::load(|id| -> Result<_, ()> {
                if cfg!(not(target_os = "aix")) {
                    let data = object.section(stash, id.name()).unwrap_or(&[]);
                    Ok(Es(data))
                } else if let Some(name) = id.x() {
                    let data = object.section(stash, name).unwrap_or(&[]);
                    Ok(Es(data))
                } else {
                    Ok(Es(&[]))
                }
            })
            .ok()?;
            sections.a.0 = &[];
            Some(Cx { dw: sections, object })
        }
    }
    pub fn module_main() {
        let st = Stash {
            b: RefCell::new(vec![]),
        };
        let c = Cx::new(
            &st,
            Object {
                d: &[1, 2, 3],
                names: vec!["a".to_string()],
            },
        )
        .unwrap();
        println!("{:?} {}", c.dw, c.object.d.len());
    }
}

mod nested_closure {
    use std::cell::RefCell;
    struct Stash {
        b: RefCell<Vec<Vec<u8>>>,
    }
    struct Object<'a> {
        d: &'a [u8],
        names: Vec<String>,
    }
    impl<'a> Object<'a> {
        fn section(&self, stash: &'a Stash, name: &str) -> Option<&'a [u8]> {
            stash.b.borrow_mut().push(vec![]);
            if self.names.iter().any(|n| n == name) {
                self.d.get(1..)
            } else {
                None
            }
        }
    }
    #[derive(Debug, Clone, Copy)]
    struct Es<'a>(&'a [u8]);
    #[derive(Clone, Copy)]
    struct Id(u8);
    impl Id {
        fn dwo_name(self) -> Option<&'static str> {
            if self.0 > 0 {
                Some("a")
            } else {
                None
            }
        }
    }
    #[derive(Debug)]
    struct Pk<R> {
        a: R,
        b: R,
        e: R,
    }
    impl<T> Pk<T> {
        fn load<F, E>(mut f: F, e: T) -> std::result::Result<Self, E>
        where
            F: FnMut(Id) -> std::result::Result<T, E>,
        {
            Ok(Pk {
                a: f(Id(0))?,
                b: f(Id(1))?,
                e,
            })
        }
    }
    struct Cx<'a> {
        object: Object<'a>,
        package: Option<Pk<Es<'a>>>,
    }
    impl<'data> Cx<'data> {
        fn new(stash: &'data Stash, object: Object<'data>, dwp: Option<Object<'data>>) -> Option<Cx<'data>> {
            let mut package = None;
            if let Some(dwp) = dwp {
                package = Some(
                    Pk::load(
                        |id| -> Result<_, u8> {
                            let data = id.dwo_name().and_then(|name| dwp.section(stash, name)).unwrap_or(&[]);
                            Ok(Es(data))
                        },
                        Es(&[]),
                    )
                    .ok()?,
                );
            }
            Some(Cx { object, package })
        }
    }
    pub fn module_main() {
        let st = Stash {
            b: RefCell::new(vec![]),
        };
        let o = |n: &str| Object {
            d: &[1, 2, 3],
            names: vec![n.to_string()],
        };
        let c = Cx::new(&st, o("a"), Some(o("a"))).unwrap();
        println!("{:?} {}", c.package, c.object.d.len());
    }
}

mod nested_in_adapters {
    // nested closures: what the outer result cannot hold ends with the call
    struct Obj<'a> {
        d: &'a [u8],
        names: Vec<String>,
    }
    impl<'a> Obj<'a> {
        fn sec(&self, n: &str) -> Option<&'a [u8]> {
            if self.names.iter().any(|x| x == n) {
                self.d.get(1..)
            } else {
                None
            }
        }
        fn len(&self) -> usize {
            self.d.len()
        }
    }
    fn run<T>(mut f: impl FnMut(Option<&'static str>) -> T) -> Vec<T> {
        vec![f(None), f(Some("a")), f(Some("b"))]
    }
    fn a<'a>(o: Obj<'a>) -> Vec<&'a [u8]> {
        run(|n| n.and_then(|n| o.sec(n)).unwrap_or(&[]))
    }
    fn b<'a>(o: Obj<'a>) -> Vec<Option<&'a [u8]>> {
        run(|n| n.map(|n| (0..2).filter_map(|_| o.sec(n)).last()).flatten())
    }
    fn c(o: Obj) -> Vec<usize> {
        run(|n| n.map(|n| n.len() + o.len()).unwrap_or(0))
    }
    pub fn module_main() {
        let d = [1u8, 2, 3];
        let o = || Obj {
            d: &d,
            names: vec!["a".into()],
        };
        println!("{:?} {:?} {:?}", a(o()), b(o()), c(o()));
    }
}

mod field_read {
    trait Reader: Clone {}
    #[derive(Clone, Copy, Debug)]
    struct Es<'a>(&'a [u8]);
    impl<'a> Reader for Es<'a> {}
    #[derive(Debug)]
    struct Fun<R> {
        name: Option<R>,
        line: u32,
        inl: Vec<Fun<R>>,
    }
    #[derive(Debug)]
    struct Unit {
        lang: Option<u8>,
    }
    #[derive(Debug)]
    struct Loc<'a> {
        file: Option<&'a str>,
        line: u32,
    }
    #[derive(Debug)]
    struct FnName<R> {
        name: R,
        lang: Option<u8>,
    }
    #[derive(Debug)]
    struct Frame<'c, R> {
        f: Option<FnName<R>>,
        loc: Option<Loc<'c>>,
    }
    struct Frames<'c, R: Reader> {
        unit: &'c Unit,
        function: &'c Fun<R>,
        inl: std::iter::Rev<std::vec::IntoIter<&'c Fun<R>>>,
        next: Option<Loc<'c>>,
    }
    enum State<'c, R: Reader> {
        Empty,
        Loc(Option<Loc<'c>>),
        Frames(Frames<'c, R>),
    }
    struct It<'c, R: Reader>(State<'c, R>);
    impl<'c, R: Reader> It<'c, R> {
        fn next(&mut self) -> Result<Option<Frame<'c, R>>, ()> {
            let frames = match &mut self.0 {
                State::Empty => return Ok(None),
                State::Loc(l) => {
                    let l = l.take();
                    self.0 = State::Empty;
                    return Ok(Some(Frame { f: None, loc: l }));
                }
                State::Frames(f) => f,
            };
            let loc = frames.next.take();
            let func = match frames.inl.next() {
                Some(f) => f,
                None => {
                    let frame = Frame {
                        f: frames.function.name.clone().map(|name| FnName {
                            name,
                            lang: frames.unit.lang,
                        }),
                        loc,
                    };
                    self.0 = State::Empty;
                    return Ok(Some(frame));
                }
            };
            let mut next = Loc {
                file: None,
                line: func.line,
            };
            if func.line > 3 {
                next.file = Some("x");
            }
            frames.next = Some(next);
            Ok(Some(Frame {
                f: func.name.clone().map(|name| FnName {
                    name,
                    lang: frames.unit.lang,
                }),
                loc,
            }))
        }
    }
    pub fn module_main() {
        let b = [1u8, 2];
        let u = Unit { lang: Some(3) };
        let f = Fun {
            name: Some(Es(&b)),
            line: 1,
            inl: vec![Fun {
                name: Some(Es(&b[1..])),
                line: 5,
                inl: vec![],
            }],
        };
        let mut it = It(State::Frames(Frames {
            unit: &u,
            function: &f,
            inl: f.inl.iter().collect::<Vec<_>>().into_iter().rev(),
            next: None,
        }));
        while let Ok(Some(x)) = it.next() {
            println!("{x:?}");
        }
        let mut l: It<Es> = It(State::Loc(Some(Loc { file: None, line: 2 })));
        println!("{:?}", l.next());
    }
}

fn main() {
    passed_to_a_fn::module_main();
    behind_an_alias::module_main();
    passed_twice::module_main();
    called_at_once::module_main();
    path_opened::module_main();
    immediate_call::module_main();
    loaders::module_main();
    method_argument::module_main();
    nested_closure::module_main();
    nested_in_adapters::module_main();
    field_read::module_main();
}
