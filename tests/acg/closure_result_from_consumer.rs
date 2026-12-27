// A callback's result that only the consumer of its iterator gives: `chain`, `zip`, `extend`, `from_iter` and `collect`
#[derive(Debug, Clone, PartialEq)]
struct T(u8);

#[derive(Debug, Clone, Copy)]
struct Reg(&'static str);

#[derive(Debug, Clone, PartialEq)]
enum Item {
    Fixture(T),
    Name(String),
    Reg(String),
}

impl From<T> for Item {
    fn from(t: T) -> Item {
        Item::Fixture(t)
    }
}

impl From<&str> for Item {
    fn from(s: &str) -> Item {
        Item::Name(s.to_string())
    }
}

impl From<Reg> for Item {
    fn from(r: Reg) -> Item {
        Item::Reg(r.0.to_string())
    }
}

trait Make: Sized {
    fn make(n: u8) -> Self;
}

impl Make for T {
    fn make(n: u8) -> T {
        T(n)
    }
}

impl Make for u8 {
    fn make(n: u8) -> u8 {
        n
    }
}

fn make<X: Make>(n: u8) -> X {
    X::make(n)
}

struct Context<'a>(&'a str);

impl<'a> Context<'a> {
    const NAMES: [&'static str; 2] = ["a", "b"];
    const REGS: [Reg; 2] = [Reg("r8"), Reg("r9")];
    const SLICE: &'static [Reg] = &[Reg("r10")];

    fn regs(&self) -> Vec<Item> {
        let own: Item = self.0.into();
        let mut all: Vec<Item> = Context::REGS.iter().map(|r| (*r).into()).collect();
        all.extend(Context::NAMES.iter().map(|n| (*n).into()));
        all.extend(Context::SLICE.iter().map(|r| (*r).into()));
        all.push(own);
        all
    }
}

fn object(n: u8) -> Box<dyn Iterator<Item = T>> {
    Box::new(std::iter::once(T(n)))
}

fn opaque(n: u8) -> impl Iterator<Item = T> {
    std::iter::once(T(n))
}

fn main() {
    println!("{:?}", Context("rax").regs());

    let mut items: Vec<Item> = vec![];
    items.extend(vec![T(1)].into_iter().map(|t| t.into()).chain(vec!["n"].into_iter().map(|s| s.into())));
    println!("{items:?}");

    for on in [false, true] {
        let a: Vec<T> = vec![T(1)].into_iter().chain(on.then(|| make(2))).collect();
        let b: Vec<T> = object(3).chain(on.then(|| make(4))).collect();
        let c = opaque(5).chain(on.then(|| make(6))).chain(Some(7).filter(|n| *n > 1).and_then(|n| Some(make(n)))).collect::<Vec<_>>();
        let d: Vec<T> = object(8).chain(Some(make(9))).chain([make(10)]).chain(vec![make(11)]).collect();
        let e: Vec<(u8, T)> = [12u8].into_iter().zip(on.then(|| make(13))).collect();
        println!("{a:?} {b:?} {c:?} {d:?} {e:?}");

        let mut f: Vec<T> = Vec::from_iter(on.then(|| make(14)));
        f.extend(on.then(|| make(15)));
        f.extend(Some(make(16)));
        println!("{f:?} {:?}", Vec::<T>::from_iter(on.then(|| make(17))));
    }
}
