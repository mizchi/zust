trait Resolve {
    type Future: ?Sized;
    fn resolve(&self) -> Self::Future;
}

impl Resolve for &[u8] {
    type Future = [u8];
    fn resolve(&self) -> Self::Future { panic!("unreachable") }
}

fn main() {}
