// Integer literals and unannotated numbers whose type a trait of the program decides, as rav1e writes them.

// The narrow and wide halves of a prediction
mod min_of_literals {
    trait As<T: 'static + Copy>: 'static + Copy {
        fn as_(self) -> T;
    }
    macro_rules! im { ($t:ty => $($u:ty)+) => { $(impl As<$u> for $t { fn as_(self) -> $u { self as $u } })+ } }
    im!(u8 => char u8 u16 i32 f32 usize);
    im!(u16 => u8 u16 i32 f32 usize);
    trait Pixel: Copy + As<i32> + As<f32> + As<u8> + As<u16> + 'static {}
    impl Pixel for u8 {}
    impl Pixel for u16 {}
    struct Pr<'a, T: Pixel> {
        d: &'a [T],
        s: usize,
    }
    impl<T: Pixel> std::ops::Index<usize> for Pr<'_, T> {
        type Output = [T];
        fn index(&self, i: usize) -> &[T] {
            &self.d[i * self.s..][..self.s]
        }
    }
    fn n2(p1: i32, p0: i32, bd: usize) -> [i32; 2] {
        [p1 + bd as i32, p0]
    }
    fn sz(a: &[i32; 2], b: &[i32; 2]) -> i64 {
        a.iter().zip(b).map(|(a, b)| ((a - b) * (a - b)) as i64).sum()
    }
    fn go<T: Pixel>(rec: &Pr<'_, T>, src: &Pr<'_, T>, t: &mut [i64; 2], h: bool, bd: usize) {
        for i in 0..2 {
            let (p1, p0, a) = if h {
                (rec[0][i].as_(), rec[1][i].as_(), [src[0][i].as_(), src[1][i].as_()])
            } else {
                (rec[i][0].as_(), rec[i][1].as_(), [src[i][0].as_(), src[i][1].as_()])
            };
            let none: [_; 2] = [p1, p0];
            let nn = n2(p1, p0, bd - 8);
            t[0] += sz(&a, &none);
            t[1] += sz(&a, &nn);
        }
    }
    pub fn main() {
        let mut t = [0; 2];
        go(
            &Pr {
                d: &[1u8, 2, 3, 4],
                s: 2,
            },
            &Pr { d: &[4, 5, 6, 7], s: 2 },
            &mut t,
            true,
            8,
        );
        go(
            &Pr {
                d: &[1u16, 2, 3, 4],
                s: 2,
            },
            &Pr { d: &[4, 5, 6, 7], s: 2 },
            &mut t,
            false,
            8,
        );
        println!("{:?}", t);
    }
}

// The shifted literal is the type whose ILog is called
mod ilog_of_a_shift {
    pub trait ILog: Sized + Copy + Ord {
        fn ilog(self) -> usize;
    }
    macro_rules! im { ($($t:ty)+) => { $(impl ILog for $t { fn ilog(self) -> usize { (<$t>::BITS - self.leading_zeros()) as usize } })+ } }
    im!(u8 u16 u32 u64 usize i32);
    fn f(w: usize, s: u32) -> (usize, usize, usize) {
        let mut y = 1 << (8 - s);
        let mut z = 1 << s;
        if y != z {
            y = z.min(y);
            z = y;
        }
        let a = y.ilog() - 1;
        let b = z.ilog();
        (a, b, (w + (y >> 1)) / y)
    }
    pub fn main() {
        println!("{:?} {:?}", f(640, 1), f(64, 6));
    }
}

// An i32 literal beside a program trait's abs and pow
mod literal_receiver {
    trait T {
        fn abs(self) -> u64;
        fn pow(self, n: u32) -> String;
    }
    impl T for i32 {
        fn abs(self) -> u64 {
            70
        }
        fn pow(self, n: u32) -> String {
            format!("p{n}")
        }
    }
    pub fn main() {
        let x = 5;
        println!("{}", x.abs());
        println!("{}", x.pow(2));
        let y = -3i32;
        println!("{}", y.abs());
        println!("{}", 7.pow(3));
    }
}

fn main() {
    min_of_literals::main();
    ilog_of_a_shift::main();
    literal_receiver::main();
}
