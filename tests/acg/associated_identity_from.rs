mod fallback {
    pub struct Owned(pub String);
}
mod facade {
    pub use super::fallback::Owned;
}
struct Local(u8);
impl Local {
    fn from(other: Local) -> Local { Local(other.0 + 1) }
}

fn main() {
    let original = fallback::Owned(String::from("moved"));
    let result = facade::Owned::from(original);
    println!("{} {}", result.0, Local::from(Local(8)).0);
}
