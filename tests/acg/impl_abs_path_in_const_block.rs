// An `impl ::core::fmt::Display for E` inside `const _: () = { .. }`, as displaydoc's derive writes it (tinystr,
// zerotrie, #658): the impl's leading `::` path, its `self`, and a trait of the block used through `&T`.
pub enum E { A, B }
pub struct D;
#[allow(non_upper_case_globals, unused_attributes, unused_qualifications)]
const _: () = {
    trait DisplayToDisplayDoc {
        fn __displaydoc_display(&self) -> Self;
    }
    impl<T: ::core::fmt::Display> DisplayToDisplayDoc for &T {
        fn __displaydoc_display(&self) -> Self {
            self
        }
    }
    impl ::core::fmt::Display for E {
        fn fmt(&self, formatter: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
            match self {
                Self::A => formatter.write_str("a"),
                Self::B => formatter.write_fmt(format_args!("b{}", (&1u8).__displaydoc_display())),
            }
        }
    }
};
const _: () = {
    impl ::core::fmt::Debug for D {
        fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
            f.write_str("d")
        }
    }
};
fn main() {
    println!("{} {} {:?}", E::A, E::B, D);
}
