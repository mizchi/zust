struct G { cache: Option<u32>, base: u32 }
impl G {
    fn area(&self, k: u32) -> u32 { self.base + k }
    fn cached(&mut self, k: u32) -> u32 {
        self.cache.unwrap_or_else(|| {
            let a = self.area(k);
            self.cache = Some(a);
            a
        })
    }
    fn cached2(&mut self, k: u32, f: impl Fn(u32) -> u32) -> u32 {
        let mut c = || { let a = f(self.area(k)); self.cache = Some(a); a };
        c()
    }
    fn cached3(&mut self, k: u32, f: impl Fn(u32) -> u32) -> u32 {
        let c = move || f(k);
        self.cache.unwrap_or_else(|| { let a = self.area(c()); self.cache = Some(a); a })
    }
}

fn main() {
    let mut g = G { cache: None, base: 5 };
    println!("{} {} {}", g.cached(1), g.cached2(2, |x| x), g.cached3(3, |x| x));
    let mut h = G { cache: None, base: 1 };
    let r = &mut h;
    let mut c = || { let x = r.area(1); r.base = x; x };
    println!("{} {}", c(), c());
    println!("{}", r.base);
}
