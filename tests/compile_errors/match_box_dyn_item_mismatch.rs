fn choose(yes: bool) -> Box<dyn Iterator<Item = u8>> {
    match yes {
        true => Box::new(std::iter::once(7u16)),
        false => Box::new(std::iter::once(9u8)),
    }
}

fn main() {
    let _ = choose(true);
}
