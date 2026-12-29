// A value copied out through a reference in a generic body does not keep the borrow of what it was read from.

mod unit {
    struct Codes(Vec<u8>);
    struct Attribute<R> {
        value: R,
    }
    impl<R: Clone> Attribute<R> {
        fn value(&self) -> R {
            self.value.clone()
        }
    }
    struct Cursor<'a, R> {
        codes: &'a Codes,
        current: Option<Attribute<R>>,
    }
    impl<'a, R: Clone> Cursor<'a, R> {
        fn current(&self) -> Option<&Attribute<R>> {
            self.current.as_ref()
        }
    }
    fn cursor<'a, R: Clone>(r: &R, codes: &'a Codes) -> Cursor<'a, R> {
        Cursor {
            codes,
            current: Some(Attribute { value: r.clone() }),
        }
    }
    struct Unit<R> {
        codes: Codes,
        header: R,
        name: Option<R>,
    }
    impl<R: Clone> Unit<R> {
        fn new(header: R, codes: Codes) -> Option<Self> {
            let mut unit = Unit {
                codes,
                header,
                name: None,
            };
            let mut name = None;
            {
                let cursor = cursor(&unit.header, &unit.codes);
                let root = cursor.current()?;
                if cursor.codes.0.len() == 1 {
                    name = Some(root.value());
                }
            }
            unit.name = name;
            Some(unit)
        }
    }
    pub fn main() {
        let text = String::from("dir");
        let unit = Unit::new(&text[..], Codes(vec![1])).unwrap();
        println!("{:?} {} {}", unit.name, unit.header, unit.codes.0.len());
    }
}

mod assigned_later {
    struct Codes(Vec<u8>);
    struct Attribute<R> {
        value: R,
    }
    impl<R: Clone> Attribute<R> {
        fn value(&self) -> R {
            self.value.clone()
        }
    }
    struct Cursor<'a, R> {
        codes: &'a Codes,
        current: Attribute<R>,
    }
    impl<'a, R> Cursor<'a, R> {
        fn current(&self) -> &Attribute<R> {
            &self.current
        }
    }
    struct Unit<R> {
        codes: Codes,
        name: R,
    }
    fn new<R: Clone>(header: R, codes: Codes) -> Unit<R> {
        let mut unit = Unit { codes, name: header };
        let name: R;
        {
            let cursor = Cursor {
                codes: &unit.codes,
                current: Attribute {
                    value: unit.name.clone(),
                },
            };
            let root = cursor.current();
            let _ = cursor.codes.0.len();
            name = root.value();
        }
        unit.name = name;
        unit
    }
    pub fn main() {
        println!("{}", new("a", Codes(vec![1])).name);
    }
}

fn main() {
    unit::main();
    assigned_later::main();
}
