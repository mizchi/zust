use std::fmt;
use core::fmt::Error as FormattingError;

struct Error { code: u8 }

mod local {
    pub mod fmt {
        pub struct Error { pub code: u8 }
    }
}

fn sink(accepted: bool) -> fmt::Result {
    if accepted {
        Ok(())
    } else {
        Err(core::fmt::Error {})
    }
}

fn main() {
    let std_error = ::std::fmt::Error {};
    let imported_module_error = fmt::Error {};
    let imported_error = FormattingError {};
    let Error { code } = Error { code: 11 };
    let custom = local::fmt::Error { code: 12 };
    println!("{} {} {} {} {}", sink(false).is_err(), std_error == imported_module_error,
        imported_error == std_error, code, custom.code);
}
