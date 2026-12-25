mod quote {
    pub mod ident_fragment {
        pub trait IdentFragment {
            fn span(&self) -> Option<u8>;
        }
    }
    pub mod spanned {
        pub trait Spanned {
            fn __span(&self) -> u8;
        }
        impl<T: ?Sized + super::Token> Spanned for T {
            fn __span(&self) -> u8 {
                42
            }
        }
    }
    pub trait Token {}
    pub fn get_span<T>(val: T) -> GetSpan<T> {
        GetSpan(GetSpanBase(val))
    }
    pub struct GetSpan<T>(GetSpanBase<T>);
    pub struct GetSpanBase<T>(T);
    impl GetSpan<u8> {
        pub fn __into_span(self) -> u8 {
            self.0 .0
        }
    }
    impl<T> GetSpanBase<T> {
        pub fn __into_span(&self) -> T {
            unreachable!()
        }
    }
    impl<T> std::ops::Deref for GetSpan<T> {
        type Target = GetSpanBase<T>;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
}
mod syn {
    pub mod spanned {
        pub trait Spanned {
            fn span(&self) -> u8;
        }
        impl<T: ?Sized + crate::quote::spanned::Spanned> Spanned for T {
            fn span(&self) -> u8 {
                self.__span()
            }
        }
    }
    pub struct Member;
    impl crate::quote::ident_fragment::IdentFragment for Member {
        fn span(&self) -> Option<u8> {
            None
        }
    }
    impl crate::quote::Token for Member {}
}
mod codegen {
    use std::slice::*;
    pub fn count(i: Iter<'_, u8>) -> usize {
        i.count()
    }
    use crate::syn::spanned::Spanned;
    pub struct A {
        pub rust_name: crate::syn::Member,
    }
    impl A {
        pub fn run(&self) {
            let x: u8 = crate::quote::get_span(self.rust_name.span()).__into_span();
            println!("{}", x);
        }
    }
}
fn main() {
    println!("{}", codegen::count([1u8, 2].iter()));
    codegen::A {
        rust_name: syn::Member,
    }
    .run();
}
