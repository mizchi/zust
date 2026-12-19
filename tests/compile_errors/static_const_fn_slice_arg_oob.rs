#[derive(Clone, Copy, Debug)]
#[repr(u8)]
enum Unit { Day = 6, Hour = 5 }
const fn bits(units: &[Unit]) -> u16 {
    let mut set = 0;
    let mut i = 0;
    while i <= units.len() {
        set |= 1 << units[i] as usize;
        i += 1;
    }
    set
}
static ALL: u16 = bits(&[Unit::Day, Unit::Hour]);
fn main() { println!("{:?}", ALL); }
