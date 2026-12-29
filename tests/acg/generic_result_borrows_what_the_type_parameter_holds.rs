// A callee's result that names its type parameter alone (`fn parse(input: &mut R) -> Header<R>`) keeps no borrow of the
// reference passed: it holds what an R holds, and the local or the temporary behind the reference may end.

mod by_mut_ref {
    trait Reader: Clone {
        fn take(&mut self, len: usize) -> Self;
    }
    #[derive(Clone, Copy)]
    struct Slice<'a> {
        s: &'a [u8],
    }
    impl<'a> Reader for Slice<'a> {
        fn take(&mut self, len: usize) -> Self {
            let r = Slice { s: &self.s[..len] };
            self.s = &self.s[len..];
            r
        }
    }
    struct Header<R> {
        buf: R,
    }
    struct Line<R> {
        sec: R,
    }
    impl<R: Reader> Header<R> {
        fn parse(input: &mut R) -> Header<R> {
            let buf = input.take(3);
            Header { buf }
        }
    }
    fn free<R: Reader>(input: &mut R) -> Header<R> {
        let buf = input.take(3);
        Header { buf }
    }
    fn r1<R: Reader>(l: &Line<R>) -> Header<R> {
        let input = &mut l.sec.clone();
        let h = Header::parse(input);
        h
    }
    fn r2<R: Reader>(l: &Line<R>) -> Header<R> {
        let input = &mut l.sec.clone();
        let h = free(input);
        h
    }
    fn r3<R: Reader>(l: &Line<R>) -> Header<R> {
        let mut c = l.sec.clone();
        let h = free(&mut c);
        h
    }
    fn r4<R: Reader>(l: &Line<R>) -> Header<R> {
        let mut c = l.sec.clone();
        let h = Header::parse(&mut c);
        h
    }
    fn r5<R: Reader>(l: &Line<R>) -> Header<R> {
        let mut c = l.sec.clone();
        let h = Header::<R>::parse(&mut c);
        h
    }
    fn r6<R: Reader>(l: &Line<R>) -> R {
        let mut c = l.sec.clone();
        let h = c.take(3);
        h
    }
    pub fn module_main() {
        let data: Vec<u8> = (0..20).collect();
        let l = Line {
            sec: Slice { s: &data },
        };
        let h = [r1(&l), r2(&l), r3(&l), r4(&l), r5(&l)];
        println!("{:?} {:?}", h.map(|h| h.buf.s.len()), r6(&l).s);
    }
}

mod with_offsets {
    use std::fmt::Debug;
    type Result<T> = std::result::Result<T, String>;
    trait Reader: Debug + Clone {
        type Offset: Copy + Debug + Default;
        fn skip(&mut self, len: Self::Offset) -> Result<()>;
        fn take(&mut self, len: usize) -> Result<Self>;
        fn len(&self) -> usize;
    }
    #[derive(Debug, Clone, Copy)]
    struct Slice<'a> {
        s: &'a [u8],
    }
    impl<'a> Reader for Slice<'a> {
        type Offset = usize;
        fn skip(&mut self, len: usize) -> Result<()> {
            if len > self.s.len() {
                return Err("eof".into());
            }
            self.s = &self.s[len..];
            Ok(())
        }
        fn take(&mut self, len: usize) -> Result<Self> {
            if len > self.s.len() {
                return Err("eof".into());
            }
            let r = Slice { s: &self.s[..len] };
            self.s = &self.s[len..];
            Ok(r)
        }
        fn len(&self) -> usize {
            self.s.len()
        }
    }
    #[derive(Debug, Clone)]
    struct Header<R, Offset = <R as Reader>::Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Copy + Debug,
    {
        offset: Offset,
        comp: Option<R>,
        buf: R,
    }
    impl<R, Offset> Header<R, Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Copy + Debug,
    {
        fn parse(input: &mut R, offset: Offset, mut comp: Option<R>) -> Result<Header<R, Offset>> {
            let buf = input.take(3)?;
            if comp.is_none() {
                comp = Some(input.take(1)?);
            }
            Ok(Header { offset, comp, buf })
        }
    }
    #[derive(Debug, Clone)]
    struct Incomplete<R, Offset = <R as Reader>::Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Copy + Debug,
    {
        header: Header<R, Offset>,
    }
    #[derive(Debug)]
    struct Line<R> {
        sec: R,
    }
    impl<R: Reader> Line<R> {
        fn program(&self, offset: R::Offset, comp: Option<R>) -> Result<Incomplete<R>> {
            let input = &mut self.sec.clone();
            input.skip(offset)?;
            let header = Header::parse(input, offset, comp)?;
            let program = Incomplete { header };
            Ok(program)
        }
    }
    struct Raw<'abbrev, R: Reader> {
        input: R,
        abb: &'abbrev [u8],
        pos: usize,
    }
    #[derive(Copy, Clone, Debug)]
    struct Attr<R: Reader> {
        name: u8,
        value: Val<R>,
    }
    #[derive(Copy, Clone, Debug)]
    enum Val<R: Reader> {
        S(R),
        N(u64),
    }
    impl<R: Reader> Attr<R> {
        fn name(&self) -> u8 {
            self.name
        }
        fn value(&self) -> Val<R> {
            self.value.clone()
        }
    }
    impl<'abbrev, R: Reader> Raw<'abbrev, R> {
        fn read_abb(&mut self) -> Result<Option<&'abbrev u8>> {
            let r = self.abb.get(self.pos);
            self.pos += 1;
            Ok(r)
        }
        fn read_attr(&mut self, n: u8) -> Result<Attr<R>> {
            let v = self.input.take(1)?;
            Ok(Attr {
                name: n,
                value: if n % 2 == 0 { Val::S(v) } else { Val::N(n as u64) },
            })
        }
    }
    struct Unit<R: Reader> {
        r: R,
        abbs: Vec<u8>,
    }
    impl<R: Reader> Unit<R> {
        fn raw(&self, o: Option<R::Offset>) -> Result<Raw<'_, R>> {
            let mut input = self.r.clone();
            if let Some(o) = o {
                input.skip(o)?;
            }
            Ok(Raw {
                input,
                abb: &self.abbs,
                pos: 0,
            })
        }
    }
    #[derive(Debug)]
    struct URef<'a, R: Reader> {
        line: &'a Line<R>,
        unit: &'a Unit<R>,
    }
    impl<R: Reader> std::fmt::Debug for Unit<R> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "Unit({:?})", self.r)
        }
    }
    impl<'a, R: Reader> Clone for URef<'a, R> {
        fn clone(&self) -> Self {
            *self
        }
    }
    impl<'a, R: Reader> Copy for URef<'a, R> {}
    impl<'a, R: Reader> std::ops::Deref for URef<'a, R> {
        type Target = Unit<R>;
        fn deref(&self) -> &Self::Target {
            self.unit
        }
    }
    struct State<'a, R: Reader> {
        entries: Raw<'a, R>,
        funcs: Vec<Func<R>>,
        addrs: Vec<u64>,
        unit: URef<'a, R>,
    }
    #[derive(Debug)]
    struct Func<R: Reader> {
        name: Option<R>,
        n: u64,
    }
    #[derive(Debug)]
    struct Function<R: Reader> {
        name: Option<R>,
        fs: Box<[Func<R>]>,
        addrs: Box<[u64]>,
    }
    fn name_entry<R>(unit: URef<R>, o: R::Offset, limit: usize) -> Result<Option<R>>
    where
        R: Reader,
    {
        let mut entries = unit.raw(Some(o))?;
        let abb = if let Some(a) = entries.read_abb()? {
            a
        } else {
            return Err("none".into());
        };
        let mut name = None;
        for i in 0..*abb {
            match entries.read_attr(i) {
                Ok(ref attr) => match attr.name() {
                    0 => {
                        if let Val::S(v) = attr.value() {
                            name = Some(v);
                        }
                    }
                    2 => {
                        if let Val::S(v) = attr.value() {
                            return Ok(Some(v));
                        }
                    }
                    _ => {}
                },
                Err(e) => return Err(e),
            }
        }
        if name.is_some() {
            return Ok(name);
        }
        if limit > 0 {
            return name_entry(unit, o, limit - 1);
        }
        Ok(None)
    }
    impl<R: Reader> Func<R> {
        fn parse(state: &mut State<R>, depth: usize) -> Result<()> {
            let unit = state.unit;
            let mut name = None;
            let mut n = 0;
            for i in 0..3u8 {
                match state.entries.read_attr(i) {
                    Ok(ref attr) => match attr.name() {
                        0 => {
                            if let Val::S(v) = attr.value() {
                                name = Some(v);
                            }
                        }
                        1 => {
                            if let Val::N(v) = attr.value() {
                                n = v;
                            }
                        }
                        _ => {}
                    },
                    Err(e) => return Err(e),
                }
            }
            if name.is_none() {
                name = name_entry(unit, Default::default(), 1)?;
            }
            state.addrs.push(n + depth as u64);
            state.funcs.push(Func { name, n });
            Ok(())
        }
    }
    impl<R: Reader> Function<R> {
        fn parse(unit: URef<R>, o: R::Offset) -> Result<Self> {
            let mut entries = unit.raw(Some(o))?;
            let abb = entries.read_abb()?.unwrap();
            let mut name = None;
            for i in 0..*abb {
                match entries.read_attr(i) {
                    Ok(ref attr) => match attr.name() {
                        0 => {
                            if let Val::S(v) = attr.value() {
                                name = Some(v);
                            }
                        }
                        _ => {}
                    },
                    Err(e) => return Err(e),
                }
            }
            let mut state = State {
                entries,
                funcs: Vec::new(),
                addrs: Vec::new(),
                unit,
            };
            Func::parse(&mut state, 0)?;
            Ok(Function {
                name,
                fs: state.funcs.into_boxed_slice(),
                addrs: state.addrs.into_boxed_slice(),
            })
        }
    }
    pub fn module_main() {
        let data: Vec<u8> = (0..20).collect();
        let l = Line {
            sec: Slice { s: &data },
        };
        println!("{:?}", l.program(2, None));
        println!("{:?}", l.program(18, None));
        let u = Unit {
            r: Slice { s: &data },
            abbs: vec![2, 3],
        };
        let r = URef { line: &l, unit: &u };
        println!("{:?}", r.line);
        println!("{:?}", name_entry(r, 1, 1));
        println!("{:?}", Function::parse(r, 1));
    }
}

mod in_a_struct {
    use std::fmt::Debug;
    type Result<T> = std::result::Result<T, String>;
    trait Reader: Debug + Clone {
        type Offset: Copy + Debug + Default;
        fn skip(&mut self, len: Self::Offset) -> Result<()>;
        fn take(&mut self, len: usize) -> Result<Self>;
        fn len(&self) -> usize;
    }
    #[derive(Debug, Clone, Copy)]
    struct Slice<'a> {
        s: &'a [u8],
    }
    impl<'a> Reader for Slice<'a> {
        type Offset = usize;
        fn skip(&mut self, len: usize) -> Result<()> {
            if len > self.s.len() {
                return Err("eof".into());
            }
            self.s = &self.s[len..];
            Ok(())
        }
        fn take(&mut self, len: usize) -> Result<Self> {
            if len > self.s.len() {
                return Err("eof".into());
            }
            let r = Slice { s: &self.s[..len] };
            self.s = &self.s[len..];
            Ok(r)
        }
        fn len(&self) -> usize {
            self.s.len()
        }
    }
    #[derive(Debug, Clone)]
    struct Header<R, Offset = <R as Reader>::Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Copy + Debug,
    {
        offset: Offset,
        comp: Option<R>,
        buf: R,
    }
    impl<R, Offset> Header<R, Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Copy + Debug,
    {
        fn parse(input: &mut R, offset: Offset, mut comp: Option<R>) -> Result<Header<R, Offset>> {
            let buf = input.take(3)?;
            if comp.is_none() {
                comp = Some(input.take(1)?);
            }
            Ok(Header { offset, comp, buf })
        }
    }
    #[derive(Debug, Clone)]
    struct Incomplete<R, Offset = <R as Reader>::Offset>
    where
        R: Reader<Offset = Offset>,
        Offset: Copy + Debug,
    {
        header: Header<R, Offset>,
    }
    #[derive(Debug)]
    struct Line<R> {
        sec: R,
    }
    impl<R: Reader> Line<R> {
        fn program(&self, offset: R::Offset, comp: Option<R>) -> Result<Incomplete<R>> {
            let mut c = self.sec.clone();
            c.skip(offset)?;
            let header = Header::parse(&mut c, offset, comp)?;
            let program = Incomplete { header };
            Ok(program)
        }
    }
    struct Raw<'abbrev, R: Reader> {
        input: R,
        abb: &'abbrev [u8],
        pos: usize,
    }
    #[derive(Copy, Clone, Debug)]
    struct Attr<R: Reader> {
        name: u8,
        value: Val<R>,
    }
    #[derive(Copy, Clone, Debug)]
    enum Val<R: Reader> {
        S(R),
        N(u64),
    }
    impl<R: Reader> Attr<R> {
        fn name(&self) -> u8 {
            self.name
        }
        fn value(&self) -> Val<R> {
            self.value.clone()
        }
    }
    impl<'abbrev, R: Reader> Raw<'abbrev, R> {
        fn read_abb(&mut self) -> Result<Option<&'abbrev u8>> {
            let r = self.abb.get(self.pos);
            self.pos += 1;
            Ok(r)
        }
        fn read_attr(&mut self, n: u8) -> Result<Attr<R>> {
            let v = self.input.take(1)?;
            Ok(Attr {
                name: n,
                value: if n % 2 == 0 { Val::S(v) } else { Val::N(n as u64) },
            })
        }
    }
    struct Unit<R: Reader> {
        r: R,
        abbs: Vec<u8>,
    }
    impl<R: Reader> Unit<R> {
        fn raw(&self, o: Option<R::Offset>) -> Result<Raw<'_, R>> {
            let mut input = self.r.clone();
            if let Some(o) = o {
                input.skip(o)?;
            }
            Ok(Raw {
                input,
                abb: &self.abbs,
                pos: 0,
            })
        }
    }
    #[derive(Debug)]
    struct URef<'a, R: Reader> {
        line: &'a Line<R>,
        unit: &'a Unit<R>,
    }
    impl<R: Reader> std::fmt::Debug for Unit<R> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "Unit({:?})", self.r)
        }
    }
    impl<'a, R: Reader> Clone for URef<'a, R> {
        fn clone(&self) -> Self {
            *self
        }
    }
    impl<'a, R: Reader> Copy for URef<'a, R> {}
    impl<'a, R: Reader> std::ops::Deref for URef<'a, R> {
        type Target = Unit<R>;
        fn deref(&self) -> &Self::Target {
            self.unit
        }
    }
    struct State<'a, R: Reader> {
        entries: Raw<'a, R>,
        funcs: Vec<Func<R>>,
        addrs: Vec<u64>,
        unit: URef<'a, R>,
    }
    #[derive(Debug)]
    struct Func<R: Reader> {
        name: Option<R>,
        n: u64,
    }
    #[derive(Debug)]
    struct Function<R: Reader> {
        name: Option<R>,
        fs: Box<[Func<R>]>,
        addrs: Box<[u64]>,
    }
    fn name_entry<R>(unit: URef<R>, o: R::Offset, limit: usize) -> Result<Option<R>>
    where
        R: Reader,
    {
        let mut entries = unit.raw(Some(o))?;
        let abb = if let Some(a) = entries.read_abb()? {
            a
        } else {
            return Err("none".into());
        };
        let mut name = None;
        for i in 0..*abb {
            match entries.read_attr(i) {
                Ok(ref attr) => match attr.name() {
                    0 => {
                        if let Val::S(v) = attr.value() {
                            name = Some(v);
                        }
                    }
                    2 => {
                        if let Val::S(v) = attr.value() {
                            return Ok(Some(v));
                        }
                    }
                    _ => {}
                },
                Err(e) => return Err(e),
            }
        }
        if name.is_some() {
            return Ok(name);
        }
        if limit > 0 {
            return name_entry(unit, o, limit - 1);
        }
        Ok(None)
    }
    impl<R: Reader> Func<R> {
        fn parse(state: &mut State<R>, depth: usize) -> Result<()> {
            let unit = state.unit;
            let mut name = None;
            let mut n = 0;
            for i in 0..3u8 {
                match state.entries.read_attr(i) {
                    Ok(ref attr) => match attr.name() {
                        0 => {
                            if let Val::S(v) = attr.value() {
                                name = Some(v);
                            }
                        }
                        1 => {
                            if let Val::N(v) = attr.value() {
                                n = v;
                            }
                        }
                        _ => {}
                    },
                    Err(e) => return Err(e),
                }
            }
            if name.is_none() {
                name = name_entry(unit, Default::default(), 1)?;
            }
            state.addrs.push(n + depth as u64);
            state.funcs.push(Func { name, n });
            Ok(())
        }
    }
    impl<R: Reader> Function<R> {
        fn parse(unit: URef<R>, o: R::Offset) -> Result<Self> {
            let mut entries = unit.raw(Some(o))?;
            let abb = entries.read_abb()?.unwrap();
            let mut name = None;
            for i in 0..*abb {
                match entries.read_attr(i) {
                    Ok(ref attr) => match attr.name() {
                        0 => {
                            if let Val::S(v) = attr.value() {
                                name = Some(v);
                            }
                        }
                        _ => {}
                    },
                    Err(e) => return Err(e),
                }
            }
            let mut state = State {
                entries,
                funcs: Vec::new(),
                addrs: Vec::new(),
                unit,
            };
            Func::parse(&mut state, 0)?;
            Ok(Function {
                name,
                fs: state.funcs.into_boxed_slice(),
                addrs: state.addrs.into_boxed_slice(),
            })
        }
    }
    pub fn module_main() {
        let data: Vec<u8> = (0..20).collect();
        let l = Line {
            sec: Slice { s: &data },
        };
        println!("{:?}", l.program(2, None));
        println!("{:?}", l.program(18, None));
        let u = Unit {
            r: Slice { s: &data },
            abbs: vec![2, 3],
        };
        let r = URef { line: &l, unit: &u };
        println!("{:?}", r.line);
        println!("{:?}", name_entry(r, 1, 1));
        println!("{:?}", Function::parse(r, 1));
    }
}

mod from_an_arc {
    use std::sync::Arc;
    #[derive(Debug, Clone, Copy)]
    struct Slice<'a> {
        s: &'a [u8],
    }
    trait Reader: Clone + std::fmt::Debug {
        fn take(&mut self, n: usize) -> Result<Self, String>;
    }
    impl<'a> Reader for Slice<'a> {
        fn take(&mut self, n: usize) -> Result<Self, String> {
            if n > self.s.len() {
                return Err("eof".into());
            }
            let r = Slice { s: &self.s[..n] };
            self.s = &self.s[n..];
            Ok(r)
        }
    }
    #[derive(Debug)]
    struct Dwarf<R> {
        info: R,
        sup: Option<Arc<Dwarf<R>>>,
    }
    #[derive(Debug)]
    struct Units<R: Reader> {
        units: Box<[R]>,
    }
    #[derive(Debug)]
    struct Sup<R: Reader> {
        units: Box<[R]>,
    }
    impl<R: Reader> Default for Sup<R> {
        fn default() -> Self {
            Sup { units: Box::default() }
        }
    }
    impl<R: Reader> Units<R> {
        fn parse(s: &Dwarf<R>) -> Result<Self, String> {
            let mut i = s.info.clone();
            let mut v = Vec::new();
            v.push(i.take(2)?);
            v.push(i.take(1)?);
            Ok(Units {
                units: v.into_boxed_slice(),
            })
        }
    }
    impl<R: Reader> Sup<R> {
        fn parse(s: &Dwarf<R>) -> Result<Self, String> {
            let mut i = s.info.clone();
            Ok(Sup {
                units: vec![i.take(1)?].into_boxed_slice(),
            })
        }
    }
    #[derive(Debug)]
    struct Context<R: Reader> {
        sections: Arc<Dwarf<R>>,
        units: Units<R>,
        sup_units: Sup<R>,
    }
    impl<R: Reader> Context<R> {
        fn from_arc(sections: Arc<Dwarf<R>>) -> Result<Context<R>, String> {
            let units = Units::parse(&sections)?;
            let sup_units = if let Some(sup) = sections.sup.as_ref() {
                Sup::parse(sup)?
            } else {
                Sup::default()
            };
            Ok(Context {
                sections,
                units,
                sup_units,
            })
        }
    }
    pub fn module_main() {
        let d: Vec<u8> = (0..9).collect();
        let sup = Arc::new(Dwarf {
            info: Slice { s: &d[4..] },
            sup: None,
        });
        println!(
            "{:?}",
            Context::from_arc(Arc::new(Dwarf {
                info: Slice { s: &d },
                sup: Some(sup)
            }))
        );
        println!(
            "{:?}",
            Context::from_arc(Arc::new(Dwarf {
                info: Slice { s: &d[..2] },
                sup: None
            }))
            .is_err()
        );
    }
}

mod getter_argument {
    // a call's result as an argument, the callee's result naming its R only
    #[derive(Clone, Debug)]
    struct H<R> {
        buf: R,
        n: u8,
    }
    trait P<R> {
        fn header(&self) -> &H<R>;
        fn add(&mut self, n: u8);
    }
    #[derive(Clone, Debug)]
    struct Inc<R> {
        h: H<R>,
        n: u8,
    }
    impl<R> P<R> for Inc<R> {
        fn header(&self) -> &H<R> {
            &self.h
        }
        fn add(&mut self, n: u8) {
            self.n += n;
        }
    }
    struct Is<R> {
        input: Vec<R>,
    }
    impl<R: Clone> Is<R> {
        fn next(&mut self, h: &H<R>) -> Result<Option<R>, String> {
            self.input.pop();
            if h.n == 0 {
                return Err("z".into());
            }
            Ok(Some(h.buf.clone()))
        }
    }
    struct Rows<R, Q: P<R>> {
        p: Q,
        is: Is<R>,
        t: u32,
    }
    impl<R: Clone, Q: P<R>> Rows<R, Q> {
        fn step(&mut self) -> Result<R, String> {
            match self.is.next(self.p.header()) {
                Err(e) => Err(e),
                Ok(None) => Err("none".to_string()),
                Ok(Some(i)) => {
                    self.p.add(3);
                    self.t += 1;
                    Ok(i)
                }
            }
        }
    }
    fn pick<R: Clone>(h: &H<R>) -> Option<R> {
        Some(h.buf.clone())
    }
    pub fn module_main() {
        let d = String::from("abc");
        let mut r = Rows {
            p: Inc {
                h: H { buf: &d[1..], n: 1 },
                n: 0,
            },
            is: Is { input: vec![] },
            t: 0,
        };
        let a = r.step().unwrap();
        let b = r.step().unwrap();
        println!("{a} {b} {} {}", r.p.n, r.t);
        let mut i = Inc {
            h: H { buf: &d[..], n: 1 },
            n: 0,
        };
        let g = pick(i.header());
        i.add(4);
        println!("{g:?} {}", i.n);
        drop(i);
        println!("{g:?}");
    }
}

mod getter_then_move {
    #[derive(Clone, Debug)]
    struct H<R> {
        buf: R,
    }
    trait P<R> {
        fn header(&self) -> &H<R>;
    }
    #[derive(Clone, Debug)]
    struct Inc<R> {
        h: H<R>,
    }
    impl<R> P<R> for Inc<R> {
        fn header(&self) -> &H<R> {
            &self.h
        }
    }
    impl<'p, R> P<R> for &'p Inc<R> {
        fn header(&self) -> &H<R> {
            &self.h
        }
    }
    #[derive(Debug)]
    struct Is<R> {
        input: R,
    }
    #[derive(Debug)]
    struct Rows<R, Q: P<R>> {
        p: Q,
        is: Is<R>,
    }
    fn one<R: Clone>(p: Inc<R>) -> Rows<R, Inc<R>> {
        let is = Is {
            input: p.header().buf.clone(),
        };
        Rows { p, is }
    }
    fn two<R: Clone, Q: P<R>>(p: Q) -> Rows<R, Q> {
        let is = Is {
            input: p.header().buf.clone(),
        };
        Rows { p, is }
    }
    pub fn module_main() {
        let d = String::from("abc");
        println!("{:?}", one(Inc { h: H { buf: &d[1..] } }));
        println!("{:?}", two(Inc { h: H { buf: &d[1..] } }));
        let i = Inc { h: H { buf: &d[2..] } };
        println!("{:?}", two(&i));
    }
}

mod getter_of_a_field {
    struct H<R> {
        buf: R,
        n: u8,
    }
    struct Inc<R> {
        h: H<R>,
        n: u8,
    }
    impl<R> Inc<R> {
        fn header(&self) -> &H<R> {
            &self.h
        }
    }
    struct Is<R> {
        input: Vec<R>,
    }
    impl<R: Clone> Is<R> {
        fn next(&mut self, h: &H<R>) -> Option<R> {
            self.input.pop();
            Some(h.buf.clone())
        }
    }
    struct Rows<R> {
        p: Inc<R>,
        is: Is<R>,
    }
    impl<R: Clone> Rows<R> {
        fn step(&mut self) -> Option<R> {
            let i = self.is.next(self.p.header());
            self.p.n += 1;
            i
        }
    }
    pub fn module_main() {
        let s = String::from("abc");
        let mut r = Rows {
            p: Inc {
                h: H { buf: &s[1..], n: 3 },
                n: 1,
            },
            is: Is { input: vec![] },
        };
        println!("{:?} {}", r.step(), r.p.h.n);
    }
}

mod field_of_a_getter {
    struct H<'a> {
        buf: &'a str,
    }
    struct I<'a> {
        h: H<'a>,
    }
    impl<'a> I<'a> {
        fn header(&self) -> &H<'a> {
            &self.h
        }
    }
    fn mk(s: &str) -> (I<'_>, &str) {
        let p = I { h: H { buf: s } };
        let b = p.header().buf;
        (p, b)
    }
    pub fn module_main() {
        let s = String::from("abc");
        let (p, b) = mk(&s);
        println!("{} {b}", p.h.buf);
    }
}

mod clone_of_a_field {
    struct H<'a> {
        buf: &'a str,
    }
    struct I<'a> {
        h: H<'a>,
    }
    impl<'a> I<'a> {
        fn header(&self) -> &H<'a> {
            &self.h
        }
    }
    fn mk(s: &str) -> (I<'_>, &str) {
        let p = I { h: H { buf: s } };
        let b = p.header().buf.clone();
        (p, b)
    }
    pub fn module_main() {
        let s = String::from("abc");
        let (p, b) = mk(&s);
        println!("{} {b}", p.h.buf);
    }
}

mod clone_of_a_parameter {
    #[derive(Clone, Debug)]
    struct E<'a>(&'a str);
    struct H<R> {
        buf: R,
    }
    struct I<R> {
        h: H<R>,
    }
    impl<R> I<R> {
        fn header(&self) -> &H<R> {
            &self.h
        }
    }
    struct Is<R> {
        input: R,
    }
    fn mk<R: Clone>(p: I<R>) -> (I<R>, Is<R>) {
        let b = Is {
            input: p.header().buf.clone(),
        };
        (p, b)
    }
    pub fn module_main() {
        let s = String::from("abc");
        let (p, b) = mk(I { h: H { buf: E(&s) } });
        println!("{:?} {:?}", p.h.buf, b.input);
    }
}

mod copy_of_a_parameter {
    #[derive(Clone, Copy, Debug)]
    struct E<'a>(&'a str);
    struct H<R> {
        buf: R,
    }
    struct I<R> {
        h: H<R>,
    }
    impl<R> I<R> {
        fn header(&self) -> &H<R> {
            &self.h
        }
    }
    struct Is<R> {
        input: R,
    }
    fn mk<R: Copy>(p: I<R>) -> (I<R>, Is<R>) {
        let b = Is { input: p.header().buf };
        (p, b)
    }
    pub fn module_main() {
        let s = String::from("abc");
        let (p, b) = mk(I { h: H { buf: E(&s) } });
        println!("{:?} {:?}", p.h.buf, b.input);
    }
}

mod clone_of_a_struct {
    #[derive(Clone, Debug)]
    struct E<'a>(&'a str);
    struct H<'a> {
        buf: E<'a>,
    }
    struct I<'a> {
        h: H<'a>,
    }
    impl<'a> I<'a> {
        fn header(&self) -> &H<'a> {
            &self.h
        }
    }
    fn mk(s: &str) -> (I<'_>, E<'_>) {
        let p = I { h: H { buf: E(s) } };
        let b = p.header().buf.clone();
        (p, b)
    }
    pub fn module_main() {
        let s = String::from("abc");
        let (p, b) = mk(&s);
        println!("{:?} {b:?}", p.h.buf);
    }
}

fn main() {
    by_mut_ref::module_main();
    with_offsets::module_main();
    in_a_struct::module_main();
    from_an_arc::module_main();
    getter_argument::module_main();
    getter_then_move::module_main();
    getter_of_a_field::module_main();
    field_of_a_getter::module_main();
    clone_of_a_field::module_main();
    clone_of_a_parameter::module_main();
    copy_of_a_parameter::module_main();
    clone_of_a_struct::module_main();
}
