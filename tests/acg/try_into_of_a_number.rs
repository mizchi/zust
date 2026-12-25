// The program's own `impl TryInto<X> for u16` (ar_archive_writer's machine types): `n.try_into()` is that impl's where
// X is the type wanted, and std's into another integer type.
#[derive(Debug, PartialEq, Clone, Copy)]
enum Machine {
    X64,
    Arm64,
}

#[derive(Debug)]
struct Unknown(u16);

#[derive(Debug)]
struct Wide(u32);

impl TryInto<Machine> for u16 {
    type Error = Unknown;
    fn try_into(self) -> Result<Machine, Unknown> {
        match self {
            0x8664 => Ok(Machine::X64),
            0xaa64 => Ok(Machine::Arm64),
            other => Err(Unknown(other)),
        }
    }
}

impl TryInto<Wide> for u16 {
    type Error = String;
    fn try_into(self) -> Result<Wide, String> {
        Ok(Wide(self as u32 * 2))
    }
}

impl TryInto<Machine> for char {
    type Error = Unknown;
    fn try_into(self) -> Result<Machine, Unknown> {
        if self == 'a' { Ok(Machine::Arm64) } else { Err(Unknown(self as u16)) }
    }
}

fn is_arm64(m: Machine) -> bool {
    m == Machine::Arm64
}

fn question(n: u16) -> Result<Machine, Unknown> {
    let m: Machine = n.try_into()?;
    Ok(m)
}

fn tail(n: u16) -> Result<Machine, Unknown> {
    n.try_into()
}

fn main() {
    let obj = [0x64u8, 0xaa];
    println!("{}", u16::from_le_bytes([obj[0], obj[1]]).try_into().is_ok_and(is_arm64));
    println!("{:?} {:?}", question(0x8664), question(1));
    println!("{:?} {:?}", tail(0xaa64), tail(2));
    let m: Machine = 0x8664u16.try_into().unwrap();
    let e: Result<Machine, _> = 3u16.try_into();
    println!("{m:?} {:?}", e.map_err(|e| e.0));
    match 9u16.try_into() {
        Ok(Machine::X64 | Machine::Arm64) => println!("known"),
        Err(e) => println!("{e:?}"),
    }
    let w: Wide = 4u16.try_into().unwrap();
    println!("{w:?} {:?}", <u16 as TryInto<Wide>>::try_into(5).map(|w| w.0));
    let small: u8 = 5u16.try_into().unwrap();
    let large: Result<u8, _> = 300u16.try_into();
    println!("{small} {}", large.is_err());
    let c: Result<Machine, _> = 'a'.try_into();
    let b: u8 = 'b'.try_into().unwrap();
    println!("{c:?} {b}");
}
