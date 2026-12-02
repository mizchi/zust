// A renamed import of the program's fn, called by its new name, is used (`unused_imports` denied)
#![deny(unused_imports)]

use crate::bar::c::cc as cal;

pub mod bar {
    pub mod c {
        pub fn cc(x: u32) -> u32 {
            x * 2
        }
    }
}

fn main() {
    println!("{}", cal(21));
}
