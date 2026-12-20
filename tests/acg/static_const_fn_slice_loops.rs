// Statics built by const fns that loop over a slice argument (jiff's `UnitSet::from_slice`): a record local
// reassigned by a method call in the loop, enum elements of the slice, an empty slice and `[x; n]`, a static in a
// function, a method chained after the loop's result, loops of integer and tuple-struct locals, and slices
// whose elements are const fn calls, casts and arithmetic
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Unit { Year = 9, Month = 8, Week = 7, Day = 6, Hour = 5, Minute = 4, Second = 3, Millisecond = 2, Microsecond = 1, Nanosecond = 0 }
#[derive(Clone, Copy, Debug)]
struct UnitSet(u16);
impl UnitSet {
    const fn empty() -> UnitSet { UnitSet(0) }
    const fn set(self, unit: Unit, is_zero: bool) -> UnitSet {
        let bit = 1 << unit as usize;
        if is_zero { UnitSet(self.0 & !bit) } else { UnitSet(self.0 | bit) }
    }
    const fn from_slice(units: &[Unit]) -> UnitSet {
        let mut set = UnitSet::empty();
        let mut i = 0;
        while i < units.len() {
            set = set.set(units[i], false);
            i += 1;
        }
        set
    }
    fn contains(self, u: Unit) -> bool { (self.0 & (1 << u as usize)) != 0 }
}
fn has_sub(s: UnitSet) -> bool {
    static SUBSECOND: UnitSet = UnitSet::from_slice(&[Unit::Millisecond, Unit::Microsecond, Unit::Nanosecond]);
    s.0 & SUBSECOND.0 != 0
}
static CAL: UnitSet = UnitSet::from_slice(&[Unit::Year, Unit::Month, Unit::Week, Unit::Day]).set(Unit::Week, true);
static EMPTY: UnitSet = UnitSet::from_slice(&[]);
static REP: UnitSet = UnitSet::from_slice(&[Unit::Hour; 3]);
const NONE: UnitSet = UnitSet::from_slice(&[]);
struct Bits;
impl Bits {
    const fn bits(units: &[Unit]) -> u16 {
        let mut set = 0;
        let mut i = 0;
        while i < units.len() {
            set |= 1 << units[i] as usize;
            i += 1;
        }
        set
    }
    const fn wrap(units: &[Unit]) -> UnitSet {
        let mut set = UnitSet::empty();
        let mut i = 0;
        while i < units.len() {
            set = UnitSet(set.0 | 1 << units[i] as usize);
            i += 1;
        }
        set
    }
    const fn twice(_units: &[Unit]) -> UnitSet {
        let mut set = UnitSet::empty();
        let mut i = 0;
        while i < 2 {
            set = set.set(Unit::Day, false);
            i += 1;
        }
        set
    }
}
static A: UnitSet = UnitSet::empty().set(Unit::Hour, false);
static B: u16 = Bits::bits(&[Unit::Day, Unit::Hour]);
static C: UnitSet = Bits::wrap(&[Unit::Day, Unit::Hour]);
static D: UnitSet = Bits::twice(&[Unit::Day, Unit::Hour]);
const fn one() -> u8 {
    1
}
const fn sum(v: &[u8]) -> u16 {
    let mut i = 0;
    let mut t = 0;
    while i < v.len() {
        t += v[i] as u16;
        i += 1;
    }
    t
}
static E: u16 = sum(&[one(), 2, 3]);
static F: usize = [one(), 2].len();
// (elements that compute are evaluated, and taken when they do not panic)
static G: u16 = sum(&[one() + 1, 2 * 3, one() as u8]);
static H: usize = [one() as u16, 2].len();
static I: usize = [(Unit::Day, -1), (Unit::Hour, 2)].len();
// (an element that recurses a finite number of times)
const fn nested_len(n: usize) -> usize {
    if n == 0 { 0 } else { [nested_len(n - 1)].len() }
}
static J: usize = nested_len(3);
fn main() {
    println!("{:?} {:?} {:?} {:?}", CAL, NONE, EMPTY, REP);
    println!("{} {}", has_sub(UnitSet(1)), has_sub(UnitSet(8)));
    println!("{} {}", CAL.contains(Unit::Year), CAL.contains(Unit::Week));
    println!("{:?} {} {:?} {:?}", A, B, C, D);
    println!("{} {} {} {} {} {}", E, F, G, H, I, J);
}
