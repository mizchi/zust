trait Pick<T> { fn pick(&self) -> T; }
impl Pick<u8> for u8 { fn pick(&self) -> u8 { *self } }
impl Pick<u16> for i32 { fn pick(&self) -> u16 { *self as u16 + 1000 } }

fn byte<T: Pick<u8>>(t: T) -> u8 { t.pick() }
fn wide<T: Pick<u16>>(t: T) -> u16 { t.pick() }

trait RefPick<T> { fn by_ref(self) -> T; }
impl RefPick<u8> for &u8 { fn by_ref(self) -> u8 { *self } }
impl RefPick<u16> for &i32 { fn by_ref(self) -> u16 { *self as u16 + 2000 } }
fn borrowed<T>(x: &T) -> u8 where for<'a> &'a T: RefPick<u8> { x.by_ref() }

trait Either<T> { fn name(&self) -> &'static str; }
impl Either<u8> for u8 { fn name(&self) -> &'static str { "u8" } }
impl Either<u8> for i32 { fn name(&self) -> &'static str { "i32" } }
fn ambiguous<T: Either<u8>>(x: T) -> &'static str { x.name() }

fn main() { println!("{} {} {} {}", byte(7), wide(7), borrowed(&7), ambiguous(7)); }
