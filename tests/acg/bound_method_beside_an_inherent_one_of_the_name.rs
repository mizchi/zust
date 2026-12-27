// A call on a value of a type parameter takes the bound's method, though the instance's type has an inherent method of
// the same name with another result (gimli's `Reader::to_string_lossy` beside `EndianSlice::to_string_lossy`).

mod sites {
    // A trait's method and an inherent one of the name: a type parameter's value takes the trait's in the generic body,
    // also where the instance is the type with the inherent one; a value of that type itself takes its own.
    use std::borrow::Cow;

    trait Reader: Clone {
        fn text(&self) -> Result<Cow<'_, str>, String>;
    }

    #[derive(Clone, Copy, Debug)]
    struct Bytes<'a>(&'a [u8]);

    impl<'a> Bytes<'a> {
        fn text(&self) -> Cow<'a, str> {
            Cow::Borrowed("own")
        }
        fn id(self) -> Self {
            self
        }
    }

    impl<'a> Reader for Bytes<'a> {
        fn text(&self) -> Result<Cow<'_, str>, String> {
            String::from_utf8(self.0.to_vec())
                .map(Cow::Owned)
                .map_err(|e| e.to_string())
        }
    }

    struct Unit<R> {
        name: Option<R>,
        dir: R,
    }

    impl<R: Reader> Unit<R> {
        fn attr(&self, k: u8) -> Result<R, String> {
            if k > 0 {
                Ok(self.dir.clone())
            } else {
                Err("no attribute".into())
            }
        }
    }

    struct UnitRef<'a, R> {
        unit: &'a Unit<R>,
    }

    impl<'a, R> std::ops::Deref for UnitRef<'a, R> {
        type Target = &'a Unit<R>;
        fn deref(&self) -> &Self::Target {
            &self.unit
        }
    }

    fn push(out: &mut String, s: &str) {
        out.push('/');
        out.push_str(s);
    }

    fn render<R: Reader>(u: UnitRef<R>, own: Bytes) -> Result<String, String> {
        // (a field behind a Deref to a reference, bound by `ref`)
        let mut out = if let Some(ref name) = u.name {
            name.text()?.into_owned()
        } else {
            String::new()
        };
        // (an inherent method's declared Result)
        push(&mut out, u.attr(1)?.text()?.as_ref());
        let attr = u.attr(1)?;
        push(&mut out, &attr.text()?);
        // (a closure's parameter)
        let names: Result<Vec<String>, String> = u.name.iter().map(|n| Ok(n.text()?.into_owned())).collect();
        push(&mut out, &names?.join(","));
        // (no R's: the inherent one)
        push(&mut out, &own.text());
        push(&mut out, &own.id().text());
        push(&mut out, &Bytes(b"z").text());
        let local = Bytes(b"y");
        push(&mut out, &local.text());
        Ok(out)
    }

    pub fn module_main() {
        let unit = Unit {
            name: Some(Bytes(b"name")),
            dir: Bytes(b"dir"),
        };
        println!("{:?}", render(UnitRef { unit: &unit }, Bytes(b"x")));
        println!("{:?}", unit.attr(0).map(|r| r.0.len()));
        println!("{}", unit.attr(1).unwrap().text());
    }
}

mod through_a_deref {
    use std::borrow::Cow;
    trait Reader: Clone {
        type Off: Copy;
        fn offset_from(&self, base: &Self) -> usize;
        fn to_lossy(&self) -> Result<Cow<'_, str>, String>;
        fn len(&self) -> usize;
    }
    #[derive(Clone, Copy, Debug)]
    struct Es<'a>(&'a [u8]);
    impl<'a> Es<'a> {
        fn offset_from(&self, base: Es<'a>) -> u8 {
            (self.0.len() - base.0.len()) as u8 + 100
        }
        fn to_lossy(&self) -> Cow<'a, str> {
            Cow::Borrowed("inh")
        }
    }
    impl<'a> Reader for Es<'a> {
        type Off = usize;
        fn offset_from(&self, base: &Es<'a>) -> usize {
            self.0.len() - base.0.len()
        }
        fn to_lossy(&self) -> Result<Cow<'_, str>, String> {
            Ok(Cow::Borrowed("tr"))
        }
        fn len(&self) -> usize {
            self.0.len()
        }
    }
    struct Sec<R> {
        r: R,
    }
    impl<R: Reader> Sec<R> {
        fn reader(&self) -> &R {
            &self.r
        }
    }
    struct Dw<R> {
        info: Sec<R>,
        name: R,
    }
    #[derive(Clone, Copy)]
    struct Ur<'a, R: Reader> {
        dw: &'a Dw<R>,
    }
    impl<'a, R: Reader> std::ops::Deref for Ur<'a, R> {
        type Target = Dw<R>;
        fn deref(&self) -> &Dw<R> {
            self.dw
        }
    }
    impl<R: Reader> Dw<R> {
        fn attr(&self, k: u8) -> Result<R, String> {
            if k > 0 {
                Ok(self.name.clone())
            } else {
                Err("k".into())
            }
        }
        fn find(&self, other: &Dw<R>) -> usize {
            let mut input = self.info.reader().clone();
            let o = other.info.reader().offset_from(&input);
            if o > 9 {
                input = other.name.clone();
            }
            o + input.len()
        }
    }
    fn render<R: Reader>(u: Ur<R>) -> Result<String, String> {
        let mut p = String::new();
        p.push_str(u.attr(1)?.to_lossy()?.as_ref());
        if let Some(ref c) = Some(u.attr(1)?) {
            p.push_str(&c.to_lossy()?.into_owned());
        }
        Ok(p)
    }
    pub fn module_main() {
        let d = Dw {
            info: Sec { r: Es(&[1, 2]) },
            name: Es(&[7]),
        };
        let e = Dw {
            info: Sec { r: Es(&[1, 2, 3, 4]) },
            name: Es(&[7]),
        };
        println!("{} {:?}", d.find(&e), render(Ur { dw: &d }));
    }
}

mod in_a_loop {
    use std::borrow::Cow;
    trait Reader: Clone {
        type Off: Copy;
        fn offset_from(&self, base: &Self) -> usize;
        fn to_lossy(&self) -> Result<Cow<'_, str>, String>;
        fn len(&self) -> usize;
    }
    #[derive(Clone, Copy, Debug)]
    struct Es<'a>(&'a [u8]);
    impl<'a> Es<'a> {
        fn offset_from(&self, base: Es<'a>) -> u8 {
            (self.0.len() - base.0.len()) as u8 + 100
        }
        fn to_lossy(&self) -> Cow<'a, str> {
            Cow::Borrowed("inh")
        }
    }
    impl<'a> Reader for Es<'a> {
        type Off = usize;
        fn offset_from(&self, base: &Es<'a>) -> usize {
            self.0.len() - base.0.len()
        }
        fn to_lossy(&self) -> Result<Cow<'_, str>, String> {
            Ok(Cow::Borrowed("tr"))
        }
        fn len(&self) -> usize {
            self.0.len()
        }
    }
    struct Sec<R> {
        r: R,
    }
    impl<R: Reader> Sec<R> {
        fn reader(&self) -> &R {
            &self.r
        }
    }
    struct Dw<R> {
        info: Sec<R>,
        name: R,
    }
    #[derive(Clone, Copy)]
    struct Ur<'a, R: Reader> {
        dw: &'a Dw<R>,
    }
    impl<'a, R: Reader> std::ops::Deref for Ur<'a, R> {
        type Target = Dw<R>;
        fn deref(&self) -> &Dw<R> {
            self.dw
        }
    }
    impl<R: Reader> Dw<R> {
        fn attr(&self, k: u8) -> Result<R, String> {
            if k > 0 {
                Ok(self.name.clone())
            } else {
                Err("k".into())
            }
        }
        fn find(&self, other: &Dw<R>) -> usize {
            let mut input = self.info.reader().clone();
            let o = other.info.reader().offset_from(&input);
            if o > 9 {
                input = other.name.clone();
            }
            o + input.len()
        }
    }
    fn render<R: Reader>(u: &Dw<R>) -> Result<String, String> {
        let mut p = String::new();
        p.push_str(u.attr(1)?.to_lossy()?.as_ref());
        if let Some(ref c) = Some(u.attr(1)?) {
            p.push_str(&c.to_lossy()?.into_owned());
        }
        Ok(p)
    }
    pub fn module_main() {
        let d = Dw {
            info: Sec { r: Es(&[1, 2]) },
            name: Es(&[7]),
        };
        let e = Dw {
            info: Sec { r: Es(&[1, 2, 3, 4]) },
            name: Es(&[7]),
        };
        println!("{} {:?}", d.find(&e), render(&d));
    }
}

mod in_a_closure {
    use std::borrow::Cow;
    trait Rd: Clone {
        fn lossy(&self) -> Result<Cow<'_, str>, String>;
    }
    #[derive(Clone, Copy, Debug)]
    struct Es<'a>(&'a [u8]);
    impl<'a> Es<'a> {
        fn lossy(&self) -> Cow<'a, str> {
            Cow::Borrowed("inh")
        }
    }
    impl<'a> Rd for Es<'a> {
        fn lossy(&self) -> Result<Cow<'_, str>, String> {
            Ok(Cow::Borrowed("tr"))
        }
    }
    fn push(p: &mut String, s: &str) {
        p.push_str(s);
    }
    struct Dw<R> {
        name: R,
    }
    impl<R: Rd> Dw<R> {
        fn attr(&self, k: u8) -> Result<R, String> {
            if k > 0 {
                Ok(self.name.clone())
            } else {
                Err("k".into())
            }
        }
    }
    fn r2<R: Rd>(u: &Dw<R>) -> Result<String, String> {
        let mut p = String::new();
        push(&mut p, u.attr(1)?.lossy()?.as_ref());
        Ok(p)
    }

    pub fn module_main() {
        println!("{:?}", r2(&Dw { name: Es(&[2]) }));
    }
}

mod after_a_try {
    use std::borrow::Cow;
    trait Rd: Clone {
        fn lossy(&self) -> Result<Cow<'_, str>, String>;
    }
    #[derive(Clone, Copy, Debug)]
    struct Es<'a>(&'a [u8]);
    impl<'a> Es<'a> {
        fn lossy(&self) -> Cow<'a, str> {
            Cow::Borrowed("inh")
        }
    }
    impl<'a> Rd for Es<'a> {
        fn lossy(&self) -> Result<Cow<'_, str>, String> {
            Ok(Cow::Borrowed("tr"))
        }
    }
    fn push(p: &mut String, s: &str) {
        p.push_str(s);
    }
    struct Dw<R> {
        name: R,
    }
    impl<R: Rd> Dw<R> {
        fn attr(&self, k: u8) -> Result<R, String> {
            if k > 0 {
                Ok(self.name.clone())
            } else {
                Err("k".into())
            }
        }
    }
    fn r3<R: Rd>(u: &Dw<R>) -> Result<String, String> {
        let mut p = String::new();
        let x = u.attr(1)?;
        push(&mut p, x.lossy()?.as_ref());
        push(&mut p, &x.lossy()?);
        push(&mut p, &x.lossy()?.into_owned());
        Ok(p)
    }

    pub fn module_main() {
        println!("{:?}", r3(&Dw { name: Es(&[2]) }));
    }
}

mod of_a_field {
    use std::borrow::Cow;
    trait Rd: Clone {
        fn lossy(&self) -> Result<Cow<'_, str>, String>;
    }
    #[derive(Clone, Copy, Debug)]
    struct Es<'a>(&'a [u8]);
    impl<'a> Es<'a> {
        fn lossy(&self) -> Cow<'a, str> {
            Cow::Borrowed("inh")
        }
    }
    impl<'a> Rd for Es<'a> {
        fn lossy(&self) -> Result<Cow<'_, str>, String> {
            Ok(Cow::Borrowed("tr"))
        }
    }
    struct Dw<R> {
        name: Option<R>,
    }
    struct Ur<'a, R> {
        d: &'a Dw<R>,
    }
    impl<'a, R> std::ops::Deref for Ur<'a, R> {
        type Target = Dw<R>;
        fn deref(&self) -> &Dw<R> {
            self.d
        }
    }
    fn r1<R: Rd>(u: Ur<R>) -> Result<String, String> {
        let p = if let Some(ref c) = u.name {
            c.lossy()?.into_owned()
        } else {
            String::new()
        };
        Ok(p)
    }
    fn r2<R: Rd>(u: &Dw<R>) -> Result<String, String> {
        let p = if let Some(ref c) = u.name {
            c.lossy()?.into_owned()
        } else {
            String::new()
        };
        Ok(p)
    }
    fn r3<R: Rd>(u: Ur<R>) -> Result<String, String> {
        match &u.name {
            Some(c) => Ok(c.lossy()?.into_owned()),
            None => Err("x".into()),
        }
    }
    fn r4<R: Rd>(u: Ur<R>) -> Result<Vec<String>, String> {
        u.name.iter().map(|c| Ok(c.lossy()?.into_owned())).collect()
    }
    pub fn module_main() {
        let d = Dw { name: Some(Es(&[1])) };
        println!(
            "{:?} {:?} {:?} {:?}",
            r1(Ur { d: &d }),
            r2(&d),
            r3(Ur { d: &d }),
            r4(Ur { d: &d })
        );
    }
}

mod of_a_match {
    use std::borrow::Cow;
    trait Rd: Clone {
        fn lossy(&self) -> Result<Cow<'_, str>, String>;
    }
    #[derive(Clone, Copy, Debug)]
    struct Es<'a>(&'a [u8]);
    impl<'a> Es<'a> {
        fn lossy(&self) -> Cow<'a, str> {
            Cow::Borrowed("inh")
        }
    }
    impl<'a> Rd for Es<'a> {
        fn lossy(&self) -> Result<Cow<'_, str>, String> {
            Ok(Cow::Borrowed("tr"))
        }
    }
    struct Dw<R> {
        name: Option<R>,
    }
    struct Ur<'a, R> {
        d: &'a Dw<R>,
    }
    impl<'a, R> std::ops::Deref for Ur<'a, R> {
        type Target = &'a Dw<R>;
        fn deref(&self) -> &Self::Target {
            &self.d
        }
    }
    fn r1<R: Rd>(u: Ur<R>) -> Result<String, String> {
        let p = if let Some(ref c) = u.name {
            c.lossy()?.into_owned()
        } else {
            String::new()
        };
        Ok(p)
    }
    fn r2<R: Rd>(u: &Dw<R>) -> Result<String, String> {
        let p = if let Some(ref c) = u.name {
            c.lossy()?.into_owned()
        } else {
            String::new()
        };
        Ok(p)
    }
    fn r3<R: Rd>(u: Ur<R>) -> Result<String, String> {
        match &u.name {
            Some(c) => Ok(c.lossy()?.into_owned()),
            None => Err("x".into()),
        }
    }
    fn r4<R: Rd>(u: Ur<R>) -> Result<Vec<String>, String> {
        u.name.iter().map(|c| Ok(c.lossy()?.into_owned())).collect()
    }
    pub fn module_main() {
        let d = Dw { name: Some(Es(&[1])) };
        println!(
            "{:?} {:?} {:?} {:?}",
            r1(Ur { d: &d }),
            r2(&d),
            r3(Ur { d: &d }),
            r4(Ur { d: &d })
        );
    }
}

fn main() {
    sites::module_main();
    through_a_deref::module_main();
    in_a_loop::module_main();
    in_a_closure::module_main();
    after_a_try::module_main();
    of_a_field::module_main();
    of_a_match::module_main();
}
