// A Copy `self` taken by value through a local reference (`temp.get()` / `temp.unwrap()` of `temp = &t0`) is a copy
// of t0: what it returns holds what t0 holds, not the loan of t0 (zune-jpeg's mcu.rs)
#[derive(Clone, Copy)]
struct W<'a>(&'a [i16]);

impl<'a> W<'a> {
    fn get(self) -> &'a [i16] {
        self.0
    }
}

fn first(s: &[i16]) -> &[i16] {
    let r;
    {
        let t0 = W(s);
        let temp = &t0;
        r = temp.get();
    }
    r
}

fn sums(samples: [&[i16]; 2]) -> (i32, i32) {
    let mut raw: [&[i16]; 2] = [&[], &[]];
    let mut opt: [&[i16]; 2] = [&[], &[]];
    for j in 0..2 {
        let t0 = W(samples[j]);
        let temp = &t0;
        raw[j] = temp.get();
        let t1 = Some(samples[j]);
        let temp = &t1;
        opt[j] = temp.unwrap();
    }
    (raw.iter().map(|s| s[0] as i32).sum(), opt.iter().map(|s| s[1] as i32).sum())
}

fn main() {
    let a = [1i16, 2, 3];
    let b = [10i16, 20, 30];
    println!("{:?} {:?}", first(&a), sums([&a, &b]));
}
