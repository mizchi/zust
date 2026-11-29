// Shapes of quote's `quote!` expansion (quote 1.0's macros, on proc-macro2):
// - a braced call in statement position with more of the block after it, whose expansion is one block:
//   `{ let mut _s = ..; quote_each_token! {_s #(#x),*} _s }`
// - a statement call whose `let`s carry a lint's attribute: they shadow the caller's names, as in the block
//   (`#[allow(unused_mut)] let (mut x, i) = x.quote_into_iter();`)
// - `<_ as Tr>::f(x)`: the trait's fn, its Self from the argument (`<_ as CheckHasIterator<true>>::check(has_iter)`)
// - a `tt` is one of rustc's glued operators, `->` / `=>` / `::` (`quote_token!`'s `($tokens:ident ->)`)

macro_rules! each {
    ($s:ident $($x:expr),*) => {{
        $( $s.push($x); )*
    }};
}

fn pushed() -> Vec<u8> {
    let mut s = Vec::new();
    each! {s 1, 2, 3}
    s
}

macro_rules! bind_twice {
    ($v:ident) => {
        #[allow(unused_mut)]
        let mut $v = $v * 2;
    };
}

fn shadowed() -> u32 {
    let x = 3;
    bind_twice!(x);
    x
}

trait Check<const B: bool>: Sized {
    fn check(self) -> u8 {
        7
    }
}

struct Has<const B: bool>;

impl Check<true> for Has<true> {}

trait Name {
    fn name(&self) -> &'static str;
}

impl Name for u8 {
    fn name(&self) -> &'static str {
        "u8"
    }
}

macro_rules! op {
    (->) => {
        "arrow"
    };
    (-) => {
        "minus"
    };
    (=>) => {
        "fat"
    };
    (::) => {
        "path"
    };
    ($t:tt) => {
        "other"
    };
}

macro_rules! each_tt {
    ($($t:tt)*) => {
        [$(op!($t)),*]
    };
}

fn main() {
    println!("{:?}", pushed());
    println!("{}", shadowed());
    println!("{} {}", <_ as Check<true>>::check(Has::<true>), <_ as Name>::name(&5u8));
    println!("{:?}", each_tt!(-> - => :: > .. ..= +));
}
