use std::ops::{Index, IndexMut};
use std::panic::Location;

trait CallerLine {
    #[track_caller]
    fn caller_line(&self) -> u32;
}

struct Reporter;

impl CallerLine for Reporter {
    fn caller_line(&self) -> u32 {
        Location::caller().line()
    }
}

trait RawCallerLine {
    #[track_caller]
    fn r#type(&self) -> u32;
}

impl RawCallerLine for &Reporter {
    fn r#type(&self) -> u32 {
        Location::caller().line()
    }
}

struct Slot {
    value: u8,
    last_write: u32,
}

impl Index<usize> for Slot {
    type Output = u8;

    fn index(&self, _: usize) -> &u8 {
        &self.value
    }
}

impl IndexMut<usize> for Slot {
    fn index_mut(&mut self, _: usize) -> &mut u8 {
        self.last_write = Location::caller().line();
        &mut self.value
    }
}

fn main() {
    let reporter = Reporter;
    let expected = line!() + 1;
    let actual = reporter.caller_line();
    assert_eq!(actual, expected);

    let reference = &reporter;
    let expected = line!() + 1;
    let actual = reference.r#type();
    assert_eq!(actual, expected);

    let reporter: &dyn CallerLine = &reporter;
    let expected = line!() + 1;
    let actual = reporter.caller_line();
    assert_eq!(actual, expected);

    let mut slot = Slot { value: 0, last_write: 0 };
    let expected = line!() + 1;
    slot[0] = 9;
    assert_eq!(slot.last_write, expected);
    assert_eq!(slot[0], 9);
}
