mod logging {
    macro_rules! trace { ($value:expr) => {{ $value + 1 }}; }
    macro_rules! message { ($value:expr) => {{ $value + 2 }}; }
    pub(crate) use {message as warn, trace};
}

mod other {
    macro_rules! message { ($value:expr) => {{ $value + 10 }}; }
    pub(crate) use message as warn;
}

mod consumer {
    use crate::logging::{trace, warn};
    use super::other::warn as other_warn;

    pub fn value() -> u32 {
        trace!(7u32) + warn!(7u32) + other_warn!(7u32)
    }
}

macro_rules! declare {
    () => {
        mod generated {
            macro_rules! message { () => { 11u32 }; }
            pub(crate) use message as warn;
        }
    };
}
declare!();

fn block() -> u32 {
    macro_rules! local { () => { 3u32 }; }
    use {local as result};
    result!()
}

mod shadowing {
    macro_rules! source { () => { 3u32 }; }
    use source as warn;

    pub fn value() -> u32 {
        let imported = warn!();
        macro_rules! warn { () => { 7u32 }; }
        imported + warn!()
    }
}

fn main() {
    assert_eq!(consumer::value(), 34);
    assert_eq!(crate::generated::warn!() + block(), 14);
    assert_eq!(shadowing::value(), 10);
}
