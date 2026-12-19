// A struct literal's fields keep their own loans (jiff's strtime `Parser`): a sub-parser built from `self.inp` and
// `self.tm` reborrows only those fields, so `self.bump()` is fine once its `inp` is read back, and a mutable
// reference stored in one field does not keep the place another field borrows from
struct Tm {
    n: u32,
}

struct Parser<'f, 'i, 't> {
    fmt: &'f [u8],
    inp: &'i [u8],
    tm: &'t mut Tm,
}

impl<'f, 'i, 't> Parser<'f, 'i, 't> {
    fn parse(&mut self) -> Result<(), ()> {
        for &b in self.fmt {
            if self.inp.first() == Some(&b) {
                self.inp = &self.inp[1..];
                self.tm.n += 1;
            }
        }
        Ok(())
    }

    fn bump(&mut self) {
        self.fmt = &self.fmt[1..];
    }

    fn sub(&mut self) -> Result<(), ()> {
        let mut p = Parser { fmt: b"ab", inp: self.inp, tm: self.tm };
        p.parse()?;
        self.inp = p.inp;
        self.bump();
        Ok(())
    }
}

struct Pair<'a, 'b> {
    x: &'a u32,
    z: &'b mut u32,
}

fn independent() {
    let a = 1;
    let mut c = 3;
    let p = Pair { x: &a, z: &mut c };
    *p.z += 1;
    let r = p.x;
    c = 7;
    println!("{r} {c}");
}

fn main() {
    let mut tm = Tm { n: 0 };
    let mut p = Parser { fmt: b"xyz", inp: b"abc", tm: &mut tm };
    p.sub().unwrap();
    println!("{} {}", p.inp.len(), p.fmt.len());
    println!("{}", tm.n);
    independent();
}
