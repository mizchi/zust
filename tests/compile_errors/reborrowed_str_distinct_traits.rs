trait First {
    fn inspect(&self, argument: &u8) -> bool;
}

trait Second {
    fn inspect(&self, argument: &bool) -> bool;
}

impl First for &str {
    fn inspect(&self, _: &u8) -> bool { true }
}

impl Second for &str {
    fn inspect(&self, _: &bool) -> bool { false }
}

fn inspect(text: &mut &str) -> bool {
    text.inspect(&1u8)
}

fn main() {
    let mut text = "text";
    let _ = inspect(&mut text);
}
