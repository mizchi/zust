// An item-position macro call inside `mod r#struct { .. }` (const-serialize 0.8): its `;` goes with the call, as in
// any module, though the module's raw name spells the keyword `struct` (and `r#enum` the keyword `enum`)
mod r#struct {
    pub trait Ser {
        const SIZE: usize;
    }
    impl Ser for u8 {
        const SIZE: usize = 1;
    }
    impl Ser for u32 {
        const SIZE: usize = 4;
    }
    pub struct Field {
        pub name: &'static str,
        pub size: usize,
        pub fits: bool,
    }
    pub trait Layout {
        const FIELDS: &'static [Field];
    }
    macro_rules! tup {
        ($($g:ident: $n:tt),*) => {
            tup!(@impl ($($g,)*) = $($g: $n),*);
        };
        (@impl $inner:ty = $($g:ident: $n:tt),*) => {
            impl<$($g: Ser),*> Layout for ($($g,)*) {
                const FIELDS: &'static [Field] = &[
                    $( Field { name: stringify!($n), size: $g::SIZE,
                        fits: std::mem::offset_of!($inner, $n) + $g::SIZE <= std::mem::size_of::<$inner>() }, )*
                ];
            }
        };
    }
    tup!(T1: 0);
    tup!(T1: 0, T2: 1);
}

mod r#enum {
    macro_rules! unit {
        ($name:ident = $n:expr) => {
            pub struct $name;
            impl $name {
                pub const N: u8 = $n;
            }
        };
    }
    unit!(Marker = 1);
    unit!(Other = 2);
    pub fn sum() -> u8 {
        Marker::N + Other::N
    }
}

use r#struct::*;

fn main() {
    for f in <(u8, u32) as Layout>::FIELDS {
        println!("{} {} {}", f.name, f.size, f.fits);
    }
    println!("{}", <(u32,) as Layout>::FIELDS.len());
    println!("{} {}", r#enum::sum(), std::mem::size_of::<r#enum::Marker>());
}
