// A method of the type behind a Deref whose Target is a shared reference (gimli's `UnitRef<'a, R>` with
// `type Target = &'a Unit<R>`): `read_unit.entries_raw(None)` borrows what read_unit holds, for 'a, not read_unit
// itself, so what it returns may leave the function beside read_unit (gimli's write::unit FilterUnit::new)
use std::ops::Deref;

struct Unit {
    data: Vec<u8>,
}

struct Raw<'a> {
    rest: &'a [u8],
}

impl Unit {
    fn entries_raw(&self, from: Option<usize>) -> Result<Raw<'_>, String> {
        let at = from.unwrap_or(0);
        if at > self.data.len() {
            return Err(format!("offset {} past {}", at, self.data.len()));
        }
        Ok(Raw { rest: &self.data[at..] })
    }
}

#[derive(Clone, Copy)]
struct UnitRef<'a> {
    unit: &'a Unit,
}

impl<'a> Deref for UnitRef<'a> {
    type Target = &'a Unit;
    fn deref(&self) -> &&'a Unit {
        &self.unit
    }
}

struct FilterUnit<'a> {
    read_unit: UnitRef<'a>,
    entries: Raw<'a>,
}

impl<'a> FilterUnit<'a> {
    fn new(read_unit: UnitRef<'a>, from: Option<usize>) -> Result<Self, String> {
        let entries = read_unit.entries_raw(from)?;
        Ok(FilterUnit { read_unit, entries })
    }
}

fn main() {
    let unit = Unit { data: vec![1, 2, 3, 4] };
    let f = FilterUnit::new(UnitRef { unit: &unit }, Some(1)).unwrap();
    println!("{:?} of {}", f.entries.rest, f.read_unit.data.len());
    match FilterUnit::new(UnitRef { unit: &unit }, Some(9)) {
        Ok(_) => println!("no error"),
        Err(e) => println!("{}", e),
    }
}
