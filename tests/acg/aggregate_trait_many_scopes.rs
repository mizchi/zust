pub struct Record(pub u32);

macro_rules! declare_traits {
    ($($name:ident),* $(,)?) => {
        $(trait $name {} impl $name for Record {})*
    };
}

declare_traits!(
    Scope000, Scope001, Scope002, Scope003, Scope004, Scope005, Scope006, Scope007, Scope008, Scope009,
    Scope010, Scope011, Scope012, Scope013, Scope014, Scope015, Scope016, Scope017, Scope018, Scope019,
    Scope020, Scope021, Scope022, Scope023, Scope024, Scope025, Scope026, Scope027, Scope028, Scope029,
    Scope030, Scope031, Scope032, Scope033, Scope034, Scope035, Scope036, Scope037, Scope038, Scope039,
    Scope040, Scope041, Scope042, Scope043, Scope044, Scope045, Scope046, Scope047, Scope048, Scope049,
    Scope050, Scope051, Scope052, Scope053, Scope054, Scope055, Scope056, Scope057, Scope058, Scope059,
    Scope060, Scope061, Scope062, Scope063, Scope064, Scope065, Scope066, Scope067, Scope068, Scope069,
);

mod first {
    pub trait ZHidden { fn score(&self) -> u32; }
    impl ZHidden for super::Record { fn score(&self) -> u32 { self.0 + 100 } }
    pub fn score(record: &super::Record) -> u32 { record.score() }
}
mod second {
    pub trait YVisible { fn score(&self) -> u32; }
    impl YVisible for super::Record { fn score(&self) -> u32 { self.0 + 1 } }
    pub fn score(record: &super::Record) -> u32 { record.score() }
}
mod call {
    use super::{Record, second::YVisible};
    pub fn score(record: &Record) -> u32 { record.score() }
}
fn main() {
    let record = Record(7);
    println!("{} {} {}", first::score(&record), second::score(&record), call::score(&record));
}
