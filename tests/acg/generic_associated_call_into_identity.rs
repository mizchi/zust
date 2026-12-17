pub mod runtime {
    pub extern crate core;
}

use core::mem::ManuallyDrop;

struct Value(u32);

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self(text.len() as u32)
    }
}

trait FromAbi {
    type Abi;
    type Anchor;
    unsafe fn from_abi(value: Self::Abi) -> Self::Anchor;
}

impl FromAbi for Value {
    type Abi = u32;
    type Anchor = ManuallyDrop<Value>;

    unsafe fn from_abi(value: u32) -> Self::Anchor {
        ManuallyDrop::new(Value(value))
    }
}

struct Wrapper {
    value: Value,
}

impl FromAbi for Wrapper {
    type Abi = <Value as FromAbi>::Abi;
    type Anchor = ManuallyDrop<Wrapper>;

    unsafe fn from_abi(value: Self::Abi) -> Self::Anchor {
        let anchor = unsafe { <Value as FromAbi>::from_abi(value) };
        crate::runtime::core::mem::ManuallyDrop::new(Wrapper {
            value: crate::runtime::core::mem::ManuallyDrop::into_inner(anchor).into(),
        })
    }
}

fn main() {
    let wrapped = unsafe { Wrapper::from_abi(37) };
    assert_eq!(wrapped.value.0, 37);
}
