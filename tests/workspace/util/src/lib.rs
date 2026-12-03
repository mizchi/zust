pub static mut CALLS: u32 = 0;
pub fn helper(x: i64) -> i64 { unsafe { CALLS += 1; } x * 2 }
pub fn pick<T: Copy>(v: &[T], i: usize) -> T { v[i] }
pub fn calls() -> u32 { unsafe { CALLS } }
// (`#[track_caller]`: a panic in them reports the line in the crate that called them)
#[track_caller]
pub fn nonneg(x: i64) -> i64 {
    if x < 0 {
        panic!("negative {}", x);
    }
    x
}
pub struct Gauge(pub i64);
impl Gauge {
    #[track_caller]
    pub fn check(&self) -> i64 {
        nonneg(self.0)
    }
}

// (#254: a tuple struct's constructor as a value in a crate, whose names are the crate's (`util__Handle`), as
// same-file's `.map(Handle)`; and two impls of std's Error kept apart by a bound the crate's own type does not meet,
// as anyhow's `impl<C, E: StdError> StdError for ContextError<C, E>` beside `.. for ContextError<C, Error>`)
#[derive(Debug)]
pub struct Handle(pub u32);
pub fn handle(x: Option<u32>) -> Option<Handle> { x.map(Handle) }
// (and `.map(Self)` in a crate's impl of a tuple struct: the impl's type is the crate's name too, `util__Handle`
// (smallvec's `ConstNonNull::new`))
impl Handle {
    pub fn of(x: Option<u32>) -> Option<Self> { x.map(Self) }
}
#[derive(Debug)]
pub struct Wrap<E>(pub E);
impl<E> std::fmt::Display for Wrap<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "wrap") }
}
impl<E: std::error::Error> std::error::Error for Wrap<E> {}
impl std::error::Error for Wrap<Handle> {}
// (#687: a trait implemented for a type of no crate, `u32` or every `T`, and called by its method's name alone in a
// body the user crate analyzes too, an `impl Trait` return's and a generic fn's: the trait and the impl are part of
// what the user is given)
pub trait Twice { fn twice(&self) -> u32; }
impl Twice for u32 { fn twice(&self) -> u32 { self * 2 } }
pub trait Tag { fn tag(&self) -> u8 { 7 } }
impl<T> Tag for T {}
pub fn opaque() -> impl std::fmt::Debug { 21u32.twice() }
pub fn tagged<T>(_t: T) -> u32 { 4u32.twice() + ().tag() as u32 }
