// `section` ties its result to the capture's borrow (`&'s self -> Option<&'s [u8]>`).
use std::cell::RefCell;
struct Stash {
    b: RefCell<Vec<Vec<u8>>>,
}
struct Object<'a> {
    d: &'a [u8],
    names: Vec<String>,
}
impl<'a> Object<'a> {
    fn section<'s>(&'s self, stash: &'a Stash, name: &str) -> Option<&'s [u8]> {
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
fn main() {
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
