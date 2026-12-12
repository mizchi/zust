struct Flag(u8);
struct OtherFlag;

impl From<OtherFlag> for bool {
    fn from(_: OtherFlag) -> bool {
        false
    }
}

impl From<Flag> for bool {
    fn from(flag: Flag) -> bool {
        flag.0 != 0
    }
}

fn present(value: Flag) -> u8 {
    match value.into() {
        true => 1,
        false => 0,
    }
}

fn main() {
    let typed: bool = Flag(1).into();
    let conditional = if OtherFlag.into() { 1 } else { 0 };
    println!("{} {} {} {}", typed, present(Flag(1)), present(Flag(0)), conditional);
}
