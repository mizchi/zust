// A default method of the program's trait implemented for `[u8]`, which the impl leaves out, called on a `Cow<[u8]>`
// a deref further (bstr's `ByteSlice::as_bstr`, globset's `.field("path", &self.path.as_bstr())`: "no method
// `as_bstr` on type `[u8]`" before)
mod bs {
    pub struct BStr([u8]);

    impl BStr {
        pub fn new(b: &[u8]) -> &BStr {
            unsafe { &*(b as *const [u8] as *const BStr) }
        }
    }

    impl std::fmt::Debug for BStr {
        fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "{:?}", String::from_utf8_lossy(&self.0))
        }
    }

    pub trait ByteSlice {
        fn as_bytes(&self) -> &[u8];
        fn as_bstr(&self) -> &BStr {
            BStr::new(self.as_bytes())
        }
        fn count_slashes(&self) -> usize {
            self.as_bytes().iter().filter(|&&b| b == b'/').count()
        }
    }

    impl ByteSlice for [u8] {
        fn as_bytes(&self) -> &[u8] {
            self
        }
    }
}

use bs::ByteSlice;
use std::borrow::Cow;

struct Candidate<'a> {
    path: Cow<'a, [u8]>,
    ext: Cow<'a, [u8]>,
}

impl<'a> std::fmt::Debug for Candidate<'a> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Candidate").field("path", &self.path.as_bstr()).field("ext", &self.ext.as_bstr()).finish()
    }
}

fn main() {
    let c = Candidate { path: Cow::Borrowed(b"a/b/c.rs"), ext: Cow::Owned(b".rs".to_vec()) };
    let s: &[u8] = b"x/y";
    println!("{:?} {:?} {} {}", c, s.as_bstr(), c.path.count_slashes(), s.count_slashes());
}
