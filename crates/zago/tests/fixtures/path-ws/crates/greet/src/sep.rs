// (an enum's variants used by `use Sep::*` in its own module, which the crate flattens under a prefix:
// a variant is not a pattern binding)
#[derive(Clone, Copy)]
pub enum Sep { Custom { pick: fn(&str) -> bool, len: usize }, Comma, Space }
impl Sep {
    pub fn matches(self, s: &str) -> bool {
        use Sep::*;
        match self {
            Comma => s == ",",
            Space => s == " ",
            Custom { pick, .. } => pick(s),
        }
    }
}
pub fn len(b: Sep) -> usize {
    use Sep::*;
    match b {
        Comma | Space => 1,
        Custom { len, .. } => len,
    }
}
