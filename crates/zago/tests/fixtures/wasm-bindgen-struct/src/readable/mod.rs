mod source;

pub fn make() -> u32 {
    source::Source::new(3).len()
}
