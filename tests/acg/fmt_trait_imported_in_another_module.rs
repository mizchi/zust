// `x.fmt(f)` in a module that imports no fmt trait but `fmt` itself, where another module of the program (a
// dependency's, bytes' `use core::fmt::{LowerHex, UpperHex};`) imports LowerHex, UpperHex or UpperExp: the trait of the
// impl the call is in, as rustc's probe takes it. Not the LowerHex impl of the receiver's type, nor the prelude's
// `impl LowerHex for u8` that the program's naming of LowerHex brings in.
mod bytes {
    use std::fmt;
    pub struct Bytes(pub Vec<u8>);
    impl fmt::Debug for Bytes {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "b{:?}", self.0)
        }
    }
    mod hex {
        use super::Bytes;
        use std::fmt::{Formatter, LowerHex, Result, UpperHex};
        impl LowerHex for Bytes {
            fn fmt(&self, f: &mut Formatter<'_>) -> Result {
                for b in &self.0 {
                    write!(f, "{:02x}", b)?;
                }
                Ok(())
            }
        }
        impl UpperHex for Bytes {
            fn fmt(&self, f: &mut Formatter<'_>) -> Result {
                for b in &self.0 {
                    write!(f, "{:02X}", b)?;
                }
                Ok(())
            }
        }
    }
}

mod exp {
    use std::fmt::UpperExp;
    pub fn big<T: UpperExp>(t: T) -> String {
        format!("{:E}", t)
    }
}

mod header {
    use crate::bytes::Bytes;
    use std::fmt;

    pub struct BytesStr(pub Bytes);
    impl fmt::Debug for BytesStr {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fmt(f)
        }
    }

    pub struct Code(pub u8);
    impl fmt::Display for Code {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fmt(f)
        }
    }
    impl fmt::Debug for Code {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            let r = &self.0;
            r.fmt(f)
        }
    }

    pub struct Ratio(pub f64);
    impl fmt::Display for Ratio {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fmt(f)
        }
    }

    pub struct Id(pub u32);
    impl fmt::LowerHex for Id {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fmt(f)
        }
    }
}

mod scoped {
    use std::fmt::{self, LowerHex};
    pub struct Hex(pub u8);
    impl fmt::LowerHex for Hex {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.fmt(f)
        }
    }
    pub fn lower<T: LowerHex>(t: &T) -> String {
        format!("{:x}", t)
    }
}

use header::{BytesStr, Code, Id, Ratio};

fn main() {
    let b = bytes::Bytes(vec![104, 105, 255]);
    println!("{:x} {:X}", b, b);
    println!("{:?}", BytesStr(bytes::Bytes(vec![1, 2])));
    println!("{} {:?} {:5}|{:<4}|", Code(255), Code(10), Code(7), Code(42));
    println!("{} {:.2}", Ratio(1500.0), Ratio(0.125));
    println!("{:x} {:#x}", Id(255), Id(4096));
    println!("{:x} {}", scoped::Hex(171), scoped::lower(&scoped::Hex(16)));
    println!("{}", exp::big(1500.0f64));
}
