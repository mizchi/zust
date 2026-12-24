// `BString::from(vec![])` among bstr's From impls for BString: the one of `Vec<u8>`, the only one an argument known as
// `Vec<_>` fits (not `From<&str>`, `From<[u8; N]>` nor `From<&BStr>`)
mod bstr {
    #[repr(transparent)]
    pub struct BStr { pub(crate) bytes: [u8] }
}
mod bstring {
    #[derive(Clone, Debug)]
    #[repr(transparent)]
    pub struct BString { bytes: Vec<u8> }
    impl BString {
        pub const fn new(bytes: Vec<u8>) -> BString { BString { bytes } }
        pub(crate) fn as_slice(&self) -> &[u8] { &self.bytes }
    }
}
mod impls {
    mod bstring {
        use std::borrow::{Cow, ToOwned};
        use crate::{bstr::BStr, bstring::BString};
        impl std::borrow::Borrow<BStr> for BString {
            fn borrow(&self) -> &BStr { unsafe { &*(self.as_slice() as *const [u8] as *const BStr) } }
        }
        impl ToOwned for BStr {
            type Owned = BString;
            fn to_owned(&self) -> BString { BString::from(self) }
        }
        impl Default for BString {
            fn default() -> BString { BString::from(vec![]) }
        }
        impl<'a, const N: usize> From<&'a [u8; N]> for BString { fn from(s: &'a [u8; N]) -> BString { BString::from(&s[..]) } }
        impl<const N: usize> From<[u8; N]> for BString { fn from(s: [u8; N]) -> BString { BString::from(&s[..]) } }
        impl<'a> From<&'a [u8]> for BString { fn from(s: &'a [u8]) -> BString { BString::from(s.to_vec()) } }
        impl From<Vec<u8>> for BString { fn from(s: Vec<u8>) -> BString { BString::new(s) } }
        impl From<BString> for Vec<u8> { fn from(s: BString) -> Vec<u8> { format!("{:?}", s).into_bytes() } }
        impl<'a> From<&'a str> for BString { fn from(s: &'a str) -> BString { BString::from(s.as_bytes().to_vec()) } }
        impl From<String> for BString { fn from(s: String) -> BString { BString::from(s.into_bytes()) } }
        impl<'a> From<&'a BStr> for BString { fn from(s: &'a BStr) -> BString { BString::from(s.bytes.to_vec()) } }
        impl<'a> From<BString> for Cow<'a, BStr> { fn from(s: BString) -> Cow<'a, BStr> { Cow::Owned(s) } }
    }
}
use bstring::BString;
fn main() {
    println!("{:?} {:?} {:?}", BString::default(), BString::from([1u8, 2]), BString::from("ab"));
    let c: std::borrow::Cow<bstr::BStr> = std::borrow::Cow::from(BString::from(vec![7u8]));
    println!("{}", c.bytes.len());
}
