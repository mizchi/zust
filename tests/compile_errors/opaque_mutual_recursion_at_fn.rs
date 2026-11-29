struct S;
impl S {
    /// The other's result, which is this one's.
    #[inline]
    pub fn a(&self) -> impl Sized {
        self.b()
    }
    fn b(&self) -> impl Sized {
        self.a()
    }
}
fn main() {
    let _ = S.a();
}
