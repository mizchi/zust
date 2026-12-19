// A `ty` or `path` fragment that a macro passes on to another `macro_rules!` call is one token tree there, as rustc
// passes it: konst's `__choose!(false $Rev $Self)` (`$Rev: path`, `$Self: ty`) takes the second type whole, where the
// first rule's `$i:ident` takes no type. The type is still a type to a `ty` matcher, inside generic arguments too.

macro_rules! choose {
    (true $then:tt $($else:tt)*) => { $then };
    (false $then:tt $else:tt) => { $else };
}

pub struct Iter<'a, T> {
    slice: &'a [T],
}
pub struct IterRev<'a, T> {
    slice: &'a [T],
}
impl<'a, T> Iter<'a, T> {
    fn of(slice: &'a [T]) -> Self {
        Iter { slice }
    }
}
impl<'a, T> IterRev<'a, T> {
    fn of(slice: &'a [T]) -> Self {
        IterRev { slice }
    }
}

macro_rules! shared {
    (is_forward = $fwd:ident, iter_forward = $Self:ty, iter_reversed = $Rev:path,) => {
        pub fn rev(self) -> choose!($fwd $Rev $Self) {
            let Self { slice } = self;
            <choose!($fwd $Rev $Self)>::of(slice)
        }
        pub fn len(&self) -> usize {
            self.slice.len()
        }
    };
}

impl<'a, T> Iter<'a, T> {
    shared! { is_forward = true, iter_forward = Iter<'a, T>, iter_reversed = IterRev<'a, T>, }
}
impl<'a, T> IterRev<'a, T> {
    shared! { is_forward = false, iter_forward = Iter<'a, T>, iter_reversed = IterRev<'a, T>, }
}

// (the first rule takes an identifier, which a type of several tokens is not; the second, one token tree)
macro_rules! kind {
    (@ $i:ident) => { "ident" };
    (@ $t:tt) => { "one token tree" };
}
macro_rules! kind_of {
    ($t:ty) => { kind!(@ $t) };
}

// (passed on through a `tt`, it is still one token tree)
macro_rules! kind_again {
    ($t:tt) => { kind!(@ $t) };
}
macro_rules! kind_of_again {
    ($t:ty) => { kind_again!($t) };
}

macro_rules! size {
    ($t:ty) => { core::mem::size_of::<$t>() };
}
macro_rules! size_of_vec {
    ($t:ty) => { size!(Vec<$t>) + size!($t) };
}

// (a type inside an expression passed on to an expression's matcher)
macro_rules! eval {
    ($e:expr) => { $e };
}
macro_rules! size_in_expr {
    ($t:ty) => { eval!(core::mem::size_of::<$t>() * 2) };
}

// (a path passed on to an expression's matcher: rustc reads the call's path there)
macro_rules! call {
    ($e:expr) => { $e };
}
macro_rules! call_path {
    ($p:path) => { call!($p(2)) };
}

fn double(x: u32) -> u32 {
    x * 2
}

fn main() {
    let v = [1u8, 2, 3];
    let it = Iter { slice: &v };
    let r: IterRev<'_, u8> = it.rev();
    let back: Iter<'_, u8> = r.rev();
    println!("{} {}", back.len(), IterRev { slice: &v[1..] }.rev().len());
    println!("{} {}", kind_of!(Vec<u8>), kind_of!(&'static str));
    println!("{}", kind_of_again!(Option<u8>));
    println!("{} {}", size_of_vec!((u8, u16)), size_of_vec!(Option<u16>));
    println!("{}", size_in_expr!(Option<u32>));
    println!("{}", call_path!(self::double));
}
