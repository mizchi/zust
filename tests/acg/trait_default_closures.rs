// Closures in a trait's default methods and associated functions: lifted as an impl's method's are, with the trait's
// `Self` among their parameters, so `Self::make(src)` in one names the implementing type's (proc-macro2's
// `FromStr2::from_str_checked`, `panic::catch_unwind(|| Self::from_str(src))`)
use std::str::FromStr;

trait Shape {
    fn sides(&self) -> u32;
    fn make(s: &str) -> Self
    where
        Self: Sized;

    fn twice_sides(&self) -> Vec<u32> {
        let f = || self.sides();
        vec![f(), f()]
    }

    fn pair(src: &str) -> (Self, Self)
    where
        Self: Sized,
    {
        let mk = || Self::make(src);
        (mk(), mk())
    }

    fn scaled(&self, by: u32) -> Vec<u32> {
        (1..=3).map(|k| k * by * self.sides()).collect()
    }
}

#[derive(Debug)]
struct Poly(u32);

impl Shape for Poly {
    fn sides(&self) -> u32 {
        self.0
    }
    fn make(s: &str) -> Self {
        Poly(s.len() as u32)
    }
}

#[derive(Debug)]
struct Lit(i32);

impl FromStr for Lit {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        s.parse::<i32>().map(Lit).map_err(|e| e.to_string())
    }
}

fn call<F: FnOnce() -> R, R>(f: F) -> R {
    f()
}

trait FromStr2: FromStr<Err = String> {
    fn valid(src: &str) -> bool;
    fn from_str_checked(src: &str) -> Result<Self, String> {
        if !Self::valid(src) {
            return Err(String::from("invalid"));
        }
        call(|| Self::from_str(src))
    }
}

impl FromStr2 for Lit {
    fn valid(src: &str) -> bool {
        !src.is_empty()
    }
}

fn main() {
    let p = Poly(4);
    println!("{:?} {:?} {:?}", p.twice_sides(), Poly::pair("abc"), p.scaled(2));
    println!("{:?} {:?} {:?}", Lit::from_str_checked("5"), Lit::from_str_checked(""), Lit::from_str_checked("q"));
}
