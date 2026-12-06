use std::fmt;
struct Writer { result: fmt::Result }
impl Writer {
    fn fail(&mut self) { self.result = self.result.and(Err(fmt::Error)); }
}
fn main() {
    let mut writer = Writer { result: Ok(()) };
    writer.fail();
    println!("{} {:?}", writer.result.is_err(), fmt::Error);
}
