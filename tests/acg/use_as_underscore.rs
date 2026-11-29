// `use m::{self, Trait as _};` (proc-macro2's wrapper.rs: `use crate::fallback::{self, FromStr2 as _};`) brings the
// trait's methods into scope and binds no name: the wildcards `_` of the module stay wildcards (a pattern
// `E::A(_) | E::B` binds nothing, E0408 otherwise), also where the trait's name is renamed for a collision (another
// `FromStr2` at the root), and through a `pub use .. as _` re-export
mod fallback {
    pub trait FromStr2 {
        fn twice(&self) -> u32;
    }

    impl FromStr2 for u32 {
        fn twice(&self) -> u32 {
            self * 2
        }
    }

    pub fn base() -> u32 {
        20
    }
}

mod prelude {
    pub use crate::fallback::FromStr2 as _;
}

mod wrapper {
    use crate::fallback::{self, FromStr2 as _};

    pub enum LexError {
        Compiler(u8),
        CompilerPanic,
        Fallback(u32),
    }

    impl LexError {
        pub fn code(&self) -> u32 {
            match self {
                LexError::Compiler(_) | LexError::CompilerPanic => 0,
                LexError::Fallback(e) => e.twice() + fallback::base(),
            }
        }
    }

    pub fn wild(v: &[u32]) -> usize {
        let _ = v.len();
        let (_, b) = (1, 2);
        let picked: Vec<_> = v.iter().map(|_| b).collect();
        picked.len()
    }
}

mod user {
    use crate::prelude::*;

    pub fn four() -> u32 {
        2u32.twice()
    }
}

// (another item of the trait's name, so the module's trait is renamed when the modules are flattened)
#[allow(dead_code)]
struct FromStr2;

fn main() {
    use wrapper::LexError;
    let es = [LexError::Compiler(1), LexError::CompilerPanic, LexError::Fallback(5)];
    let codes: Vec<u32> = es.iter().map(|e| e.code()).collect();
    println!("{:?} {} {}", codes, wrapper::wild(&[7, 8, 9]), user::four());
}
