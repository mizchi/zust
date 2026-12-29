// A nested closure borrows the outer one's capture for the call of an adapter that keeps no closure
// (`id.dwo_name().and_then(|name| dwp.section(stash, name))` of backtrace).

mod object {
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

mod package {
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

fn main() {
    object::module_main();
    package::module_main();
}
