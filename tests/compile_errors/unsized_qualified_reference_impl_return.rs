trait Resolve { type Future: ?Sized; }
impl Resolve for &[u8] { type Future = [u8]; }

fn resolve() -> <&'static [u8] as Resolve>::Future { panic!("unreachable") }

fn main() {}
