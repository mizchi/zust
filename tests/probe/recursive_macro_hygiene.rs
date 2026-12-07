macro_rules! collect_args {
    ([$($args:expr),*]) => { ($($args),*) };
    ([$($args:expr),*] $next:expr $(,$rest:expr)*) => {
        match $next {
            argument => collect_args!([$($args,)* argument] $($rest),*)
        }
    };
}

fn main() {
    assert_eq!(collect_args!([] "f", 17u32, true), ("f", 17, true));
}
