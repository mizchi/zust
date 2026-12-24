// A `&Box<String>` (`&Box<T>`) where a `&str` (a `&T`, or what T derefs to) is expected: the box's pointer, deref
// coerced as rustc does, as a fn's tail and as the first branch of a match / if / if let when those after are `&&str`
// or `&str` (target-lexicon's `CustomVendor::as_str`)
enum CustomVendor {
    Owned(Box<String>),
    Static(&'static str),
}

impl CustomVendor {
    fn as_str(&self) -> &str {
        match self {
            CustomVendor::Owned(s) => s,
            CustomVendor::Static(s) => s,
        }
    }
}

fn tail(b: &Box<String>) -> &str {
    b
}

fn of_u32(b: &Box<u32>) -> &u32 {
    b
}

fn nested(o: &Option<Box<String>>) -> &str {
    match o {
        Some(s) => s,
        None => "none",
    }
}

fn branch(b: &Box<String>, c: bool) -> &str {
    if c { b } else { "no" }
}

fn first_some<'a>(o: &'a Option<Box<String>>, d: &'a &'static str) -> &'a str {
    if let Some(s) = o { s } else { d }
}

fn main() {
    let a = CustomVendor::Owned(Box::new(String::from("own")));
    let b = CustomVendor::Static("stat");
    println!("{} {}", a.as_str(), b.as_str());
    let bs = Box::new(String::from("boxed"));
    println!("{} {}", tail(&bs), tail(&bs).len());
    println!("{}", of_u32(&Box::new(7)) + 1);
    println!("{} {}", nested(&Some(bs.clone())), nested(&None));
    println!("{} {}", branch(&bs, true), branch(&bs, false));
    println!("{} {}", first_some(&Some(bs.clone()), &"dflt"), first_some(&None, &"dflt"));
}
