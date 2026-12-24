// A match arm of a macro whose guard ends in a name, `v if v == $variant as u16 => ..` (zip's
// `extra_field_match!`): the guard's `u16` is a type, not a binding the hygiene renames.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u16)]
enum Used {
    A = 1,
    B = 7,
}
macro_rules! field_match {
    ($x:expr, $( $variant:path ),+ $(,)?) => {
        match $x {
            $(
                v if v == $variant as u16 => Ok($variant),
            )+
            _ => Err(()),
        }
    };
}
fn conv(value: u16) -> Result<Used, ()> {
    field_match!(value, Used::A, Used::B,)
}
fn main() {
    println!("{:?} {:?} {:?}", conv(1), conv(7), conv(3));
}
