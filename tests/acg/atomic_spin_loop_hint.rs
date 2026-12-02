#![allow(deprecated)]

use core::sync::atomic::{spin_loop_hint as spin, AtomicUsize, Ordering};

fn run(f: fn()) {
    f();
}

mod atomic {
    pub fn spin_loop_hint() -> u32 { 7 }
}

mod own {
    pub mod atomic {
        pub fn spin_loop_hint() -> u32 { 20 }
    }
}

fn main() {
    println!("{}", atomic::spin_loop_hint());
    imported();
    through_glob();
    local_items();
    value_and_module_imports::run();
    same_named_associated_item::run();
    chained_standard_imports::run();
    imported_module_shadowed_by_a_type::run();
    glob_shadowed_by_inner_imports::run();
    module_glob_shadowed_by_inner_imports::run();
    unrelated_const_parameter::run();
    type_only_hint::run();
    globbed_standard_alias::run();
    split_namespaces::run();
    local_std_root::run();
    enum_variant_shadow::run();
    forwarded_value::run();
    std_root_glob::run();
    single_segment_alias::run();
    standard_crate_alias::run();
}

fn imported() {
    use core::sync::atomic::{self};
    let _: () = atomic::spin_loop_hint();
    std::sync::atomic::spin_loop_hint();
    run(spin);
    run(core::sync::atomic::spin_loop_hint);
    let counter = AtomicUsize::new(2);
    while counter.fetch_sub(1, Ordering::Relaxed) != 0 {
        atomic::spin_loop_hint();
    }
    println!("{}", own::atomic::spin_loop_hint() + 22);
}

fn through_glob() {
    use std::sync::atomic::*;
    run(spin_loop_hint);
    {
        fn spin_loop_hint() -> u32 { 9 }
        assert_eq!(spin_loop_hint(), 9);
    }
    {
        unsafe extern "C" {
            #[link_name = "getpid"]
            fn spin_loop_hint() -> i32;
        }
        assert!(unsafe { spin_loop_hint() } > 0);
    }
}


fn local_items() {
    use std::sync::*;
    use std::sync::atomic::*;
    mod local {
        pub type atomic = u32;
    }
    {
        use local::atomic;
        let n: atomic = 31;
        assert_eq!(n, 31);
    }
    {
        fn atomic() -> u32 { 30 }
        atomic::spin_loop_hint();
        assert_eq!(atomic(), 30);
    }
    {
        mod atomic { pub fn spin_loop_hint() -> u32 { 11 } }
        struct spin_loop_hint;
        let _: spin_loop_hint = spin_loop_hint;
        assert_eq!(atomic::spin_loop_hint(), 11);
    }
}

mod value_and_module_imports {
    mod own {
        pub fn atomic() -> u32 { 17 }
    }
    use own::atomic;
    use std::sync::*;

    pub fn run() {
        let _: () = atomic::spin_loop_hint();
        assert_eq!(atomic(), 17);
    }
}

mod same_named_associated_item {
    fn spin_loop_hint() -> u32 { 19 }
    struct S;
    impl S {
        fn spin_loop_hint() -> u32 { 23 }
        fn run() -> u32 { spin_loop_hint() }
    }
    pub fn run() {
        assert_eq!(S::run(), 19);
        assert_eq!(S::spin_loop_hint(), 23);
    }
}

mod chained_standard_imports {
    use std::sync;
    use sync::atomic;
    use atomic::spin_loop_hint as hint;

    pub fn run() {
        let _: () = hint();
        let _: () = atomic::spin_loop_hint();
        {
            use core::sync as threaded;
            use threaded::atomic::*;
            spin_loop_hint();
        }
    }
}

mod imported_module_shadowed_by_a_type {
    use std::sync::atomic;

    pub fn run() {
        let _: () = atomic::spin_loop_hint();
        {
            struct atomic;
            impl atomic {
                fn spin_loop_hint() -> u32 { 37 }
            }
            use atomic as forwarded_type;
            let direct: u32 = atomic::spin_loop_hint();
            let alias: u32 = forwarded_type::spin_loop_hint();
            assert_eq!((direct, alias), (37, 37));
        }
    }
}

mod glob_shadowed_by_inner_imports {
    use std::sync::atomic::*;
    mod own {
        pub fn spin_loop_hint() -> u32 { 29 }
    }

    pub fn run() {
        spin_loop_hint();
        {
            use own::spin_loop_hint;
            assert_eq!(spin_loop_hint(), 29);
        }
        {
            use own::*;
            assert_eq!(spin_loop_hint(), 29);
        }
    }
}

mod module_glob_shadowed_by_inner_imports {
    use std::sync::*;
    mod own {
        pub mod atomic {
            pub fn value() -> u32 { 31 }
        }
    }

    pub fn run() {
        atomic::spin_loop_hint();
        {
            use own::atomic;
            assert_eq!(atomic::value(), 31);
        }
        {
            use own::*;
            assert_eq!(atomic::value(), 31);
        }
    }
}

mod unrelated_const_parameter {
    fn spin_loop_hint() -> u32 { 37 }

    pub fn run() {
        #[allow(non_upper_case_globals)]
        fn generic<const spin_loop_hint: usize>() -> usize {
            spin_loop_hint
        }
        assert_eq!(generic::<3>(), 3);
        assert_eq!(spin_loop_hint(), 37);
    }
}

mod type_only_hint {
    use std::sync::atomic::*;
    mod own {
        pub type spin_loop_hint = u32;
    }
    pub fn run() {
        use own::spin_loop_hint;
        spin_loop_hint();
        let n: spin_loop_hint = 7;
        assert_eq!(n, 7);
    }
}

mod globbed_standard_alias {
    mod source {
        pub use std::sync;
    }
    mod layer {
        pub use super::source::*;
    }
    use layer::*;
    use sync::atomic;

    pub fn run() {
        atomic::spin_loop_hint();
        {
            use source::*;
            use sync::atomic as local_atomic;
            local_atomic::spin_loop_hint();
        }
    }
}

mod split_namespaces {
    mod own {
        pub type spin_loop_hint = u32;
    }
    use own::spin_loop_hint;
    use std::sync::atomic::*;

    pub fn run() {
        spin_loop_hint();
        let n: spin_loop_hint = 7;
        assert_eq!(n, 7);
        let spin_loop_hint: fn() -> u32 = || 13;
        assert_eq!(spin_loop_hint(), 13);
    }
}

mod local_std_root {
    mod std {
        pub mod sync {
            pub mod atomic {
                pub fn spin_loop_hint() -> u32 { 7 }
            }
        }
    }
    use std::sync::atomic::*;

    pub fn run() {
        assert_eq!(spin_loop_hint(), 7);
    }
}

mod enum_variant_shadow {
    use std::sync::atomic::*;

    enum E {
        spin_loop_hint(u32),
    }

    fn variant_payload(e: E) -> u32 {
        let E::spin_loop_hint(value) = e;
        value
    }

    pub fn run() {
        spin_loop_hint();
        {
            use E::*;
            assert_eq!(variant_payload(spin_loop_hint(33)), 33);
        }
        {
            use E::spin_loop_hint;
            assert_eq!(variant_payload(spin_loop_hint(47)), 47);
        }
    }
}

mod forwarded_value {
    mod provider {
        pub fn atomic() -> u32 { 53 }
    }

    mod first {
        pub use super::provider::atomic as forwarded;
    }

    mod second {
        pub use super::first::*;
    }

    use second::forwarded as atomic;
    use std::sync::*;

    pub fn run() {
        let _: () = atomic::spin_loop_hint();
        assert_eq!(atomic(), 53);
    }
}

mod std_root_glob {
    mod exported {
        use std as standard;
        pub use standard::*;
    }
    use exported::*;
    use sync::atomic;

    pub fn run() {
        let _: () = atomic::spin_loop_hint();
    }
}

mod single_segment_alias {
    use std::sync::atomic;
    use atomic as alias;
    use alias::spin_loop_hint;

    pub fn run() {
        let _: () = spin_loop_hint();
    }
}

mod standard_crate_alias {
    use std as standard;
    use standard::sync::atomic;

    pub fn run() {
        let _: () = atomic::spin_loop_hint();
    }
}
