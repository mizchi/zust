mod warn {
    use std::marker::PhantomData;
    pub trait Warning {
        const ID: u32;
    }

    #[allow(non_camel_case_types)]
    pub struct hoisted {}

    mod __hoisted {
        use super::*;
        pub(crate) enum __Callable<T: 'static> {
            #[allow(non_camel_case_types)]
            hoisted,
            PhantomData(PhantomData<(T,)>),
        }
        impl<T: 'static> __Callable<T> {
            fn __run_if_enabled(arg0: &Vec<T>, arg1: u32) {
                fn hoisted<T: 'static>(value: &Vec<T>, n: u32) {
                    println!("hoisted {} {}", value.len(), n);
                }
                if <hoisted as Warning>::ID == 7 {
                    hoisted(arg0, arg1);
                }
            }
        }
        impl<T: 'static> std::ops::Deref for __Callable<T> {
            type Target = fn(&Vec<T>, u32);
            fn deref(&self) -> &Self::Target {
                &(Self::__run_if_enabled as fn(&Vec<T>, u32))
            }
        }
    }
    pub use __hoisted::__Callable::*;

    impl Warning for hoisted {
        const ID: u32 = 7;
    }
}
fn main() {
    let v = vec![1u8, 2, 3];
    crate::warn::hoisted(&v, 5);
    let w: Vec<String> = vec![];
    crate::warn::hoisted(&w, 6);
}
