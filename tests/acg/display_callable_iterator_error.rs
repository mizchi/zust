use std::fmt;

struct Decode<F>(F);

impl<F, R, E> fmt::Display for Decode<F>
where
    F: Clone + FnOnce() -> R,
    R: IntoIterator<Item = Result<char, E>>,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for item in self.0.clone()() {
            f.write_str(if item.is_ok() { "ok" } else { "err" })?;
        }
        Ok(())
    }
}

fn main() {
    println!("{}", Decode(|| core::char::decode_utf16(vec![65u16, 0xd800, 66])));
}
