// A name a macro body binds in a nested pattern (`Err(Some(e)) =>`) is its own: the caller's `e` passed for `$err`
// stays the caller's (nom's `alt_trait_inner!`).
#[derive(Debug)]
struct Fail(Vec<u32>);

impl Fail {
    fn or(self, other: Fail) -> Fail {
        let mut v = self.0;
        v.extend(other.0);
        Fail(v)
    }
}

fn a(x: u32) -> Result<u32, Option<Fail>> {
    if x == 1 { Ok(10) } else { Err(Some(Fail(vec![1]))) }
}
fn b(x: u32) -> Result<u32, Option<Fail>> {
    if x == 2 { Ok(20) } else { Err(Some(Fail(vec![2]))) }
}
fn c(x: u32) -> Result<u32, Option<Fail>> {
    if x == 3 { Ok(30) } else { Err(Some(Fail(vec![3]))) }
}

// The inner rule binds its own `e` in a nested pattern while its caller passes another `e` for `$err`.
macro_rules! inner {
    ($input:expr, $err:expr, $head:ident $($id:ident)+) => (
        match $head($input) {
            Err(Some(e)) => {
                let err = $err.or(e);
                inner!($input, err, $($id)+)
            }
            res => res,
        }
    );
    ($input:expr, $err:expr, $head:ident) => (
        Err(Some($err))
    );
}

macro_rules! alt {
    ($x:expr; $first:ident $($rest:ident)+) => (
        match $first($x) {
            Err(Some(e)) => inner!($x, e, $($rest)+ end),
            res => res,
        }
    );
}

fn first_of(x: u32) -> Result<u32, Option<Fail>> {
    alt!(x; a b c)
}

fn main() {
    println!("{:?}", first_of(1));
    println!("{:?}", first_of(3));
    println!("{:?}", first_of(5));
}
