// A closure that captures two `FnOnce` parameters by value (both of size 0) calls each once: two captures, not one.
// A `&mut self` method whose other parameter is a type parameter of its own, with bounds that name no lifetime,
// cannot store what that argument borrows in self (ipnet's parser).
struct Parser<'a> {
    s: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn read_atomically<T, F>(&mut self, cb: F) -> Option<T>
    where
        F: FnOnce(&mut Parser) -> Option<T>,
    {
        let pos = self.pos;
        let r = cb(self);
        if r.is_none() {
            self.pos = pos;
        }
        r
    }

    fn read_or<T>(&mut self, parsers: &mut [Box<dyn FnMut(&mut Parser) -> Option<T> + 'static>]) -> Option<T> {
        for pf in parsers {
            if let Some(r) = self.read_atomically(|p: &mut Parser| pf(p)) {
                return Some(r);
            }
        }
        None
    }

    fn read_seq_3<A, B, C, PA, PB, PC>(&mut self, pa: PA, pb: PB, pc: PC) -> Option<(A, B, C)>
    where
        PA: FnOnce(&mut Parser) -> Option<A>,
        PB: FnOnce(&mut Parser) -> Option<B>,
        PC: FnOnce(&mut Parser) -> Option<C>,
    {
        self.read_atomically(move |p| {
            let a = pa(p);
            let b = if a.is_some() { pb(p) } else { None };
            let c = if b.is_some() { pc(p) } else { None };
            match (a, b, c) {
                (Some(a), Some(b), Some(c)) => Some((a, b, c)),
                _ => None,
            }
        })
    }

    fn read_char(&mut self) -> Option<u8> {
        if self.pos < self.s.len() {
            self.pos += 1;
            Some(self.s[self.pos - 1])
        } else {
            None
        }
    }

    fn read_given(&mut self, c: u8) -> Option<u8> {
        self.read_atomically(|p| p.read_char().filter(|&x| x == c))
    }
}

fn both<A, B, PA: FnOnce() -> A, PB: FnOnce() -> B>(pa: PA, pb: PB) -> (A, B) {
    let f = move || {
        let a = pa();
        let b = pb();
        (a, b)
    };
    f()
}

fn main() {
    let mut p = Parser { s: b"abcx", pos: 0 };
    println!("{:?}", p.read_seq_3(|p| p.read_char(), |p| p.read_char(), |p| p.read_given(b'c')));
    let mut ps: Vec<Box<dyn FnMut(&mut Parser) -> Option<u8>>> = vec![Box::new(|p| p.read_given(b'y')), Box::new(|p| p.read_given(b'x'))];
    println!("{:?} {}", p.read_or(&mut ps), p.pos);
    println!("{:?} {}", p.read_or(&mut ps), p.pos);
    let s = String::from("s");
    println!("{:?}", both(|| 1, move || s.len()));
}
