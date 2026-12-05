macro_rules! cfg_time { ($($item:item)*) => { $($item)* } }
cfg_time! {
    mod level {
        use std::{array, fmt};
        #[derive(Default, Debug)]
        pub struct L(Vec<u8>);
        pub struct Lv { pub level: usize, pub slot: [L; 4] }
        impl Lv { pub fn new(level: usize) -> Lv { Lv { level, slot: array::from_fn(|_| L::default()) } } }
        impl fmt::Debug for Lv { fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self.level) } }
    }
}
fn main() { let l = level::Lv::new(1); println!("{:?} {:?}", l, l.slot); }
