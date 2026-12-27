use std::fmt::Write;

macro_rules! describe {
    ($kind:ident, $name:expr) => {
        ::std::format!(
            ::std::concat!("attribute {} in ", ::core::stringify!($kind)),
            $name
        )
    };
}

fn main() {
    let mut message = describe!(Struct, "name");
    write!(&mut message, core::concat!(" (", "id {})"), 7).unwrap();
    println!("{}", message);
    println!(std::stringify!(Field));
}
