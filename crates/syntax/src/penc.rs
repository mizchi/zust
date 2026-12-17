//! The encoding of a built program (sema's Program) and what it holds, to keep it between builds: each value as its
//! fields in their order, nothing left out, no bitmask (unlike enc's, made small for many summaries). Interned
//! values (`&'static Ty`, ..) are written as what they point to and interned again when read. A map or a set keeps
//! its capacity and its order: read back, it is filled in that order into one of that capacity, as the program's
//! were. Most impls are made by scripts/gen_penc.py (the `*_penc.rs` modules), from the types' definitions

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasher, Hash};

pub trait PEnc: Sized {
    fn penc(&self, w: &mut Vec<u8>);
    fn pdec(r: &mut PRd) -> Option<Self>;
}

pub struct PRd<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> PRd<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        PRd { d, pos: 0 }
    }
    pub fn at_end(&self) -> bool {
        self.pos == self.d.len()
    }
    #[inline]
    pub fn u8(&mut self) -> Option<u8> {
        let b = *self.d.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    #[inline]
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.d.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(s)
    }
    #[inline]
    pub fn var(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    /// A length, which the rest of the input must be able to hold (each element takes a byte at least)
    #[inline]
    pub fn len(&mut self) -> Option<usize> {
        let n = usize::try_from(self.var()?).ok()?;
        (n <= self.d.len() - self.pos).then_some(n)
    }
}

#[inline]
pub fn put_var(w: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            w.push(b);
            return;
        }
        w.push(b | 0x80);
    }
}

impl PEnc for bool {
    fn penc(&self, w: &mut Vec<u8>) {
        w.push(*self as u8)
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        match r.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

impl PEnc for u8 {
    fn penc(&self, w: &mut Vec<u8>) {
        w.push(*self)
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        r.u8()
    }
}

macro_rules! penc_unsigned {
    ($($t:ty),*) => {$(
        impl PEnc for $t {
            #[inline]
            fn penc(&self, w: &mut Vec<u8>) {
                put_var(w, *self as u64)
            }
            #[inline]
            fn pdec(r: &mut PRd) -> Option<Self> {
                <$t>::try_from(r.var()?).ok()
            }
        }
    )*};
}
penc_unsigned!(u16, u32, u64, usize);

macro_rules! penc_signed {
    ($($t:ty),*) => {$(
        impl PEnc for $t {
            #[inline]
            fn penc(&self, w: &mut Vec<u8>) {
                let v = *self as i64;
                put_var(w, ((v << 1) ^ (v >> 63)) as u64)
            }
            #[inline]
            fn pdec(r: &mut PRd) -> Option<Self> {
                let v = r.var()?;
                <$t>::try_from(((v >> 1) as i64) ^ -((v & 1) as i64)).ok()
            }
        }
    )*};
}
penc_signed!(i8, i16, i32, i64, isize);

impl PEnc for u128 {
    fn penc(&self, w: &mut Vec<u8>) {
        w.extend_from_slice(&self.to_le_bytes())
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        Some(u128::from_le_bytes(r.take(16)?.try_into().ok()?))
    }
}

impl PEnc for i128 {
    fn penc(&self, w: &mut Vec<u8>) {
        w.extend_from_slice(&self.to_le_bytes())
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        Some(i128::from_le_bytes(r.take(16)?.try_into().ok()?))
    }
}

impl PEnc for f64 {
    fn penc(&self, w: &mut Vec<u8>) {
        w.extend_from_slice(&self.to_bits().to_le_bytes())
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        Some(f64::from_bits(u64::from_le_bytes(r.take(8)?.try_into().ok()?)))
    }
}

impl PEnc for char {
    fn penc(&self, w: &mut Vec<u8>) {
        put_var(w, *self as u64)
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        char::from_u32(u32::try_from(r.var()?).ok()?)
    }
}

impl PEnc for () {
    fn penc(&self, _: &mut Vec<u8>) {}
    fn pdec(_: &mut PRd) -> Option<Self> {
        Some(())
    }
}

impl PEnc for String {
    #[inline]
    fn penc(&self, w: &mut Vec<u8>) {
        put_var(w, self.len() as u64);
        w.extend_from_slice(self.as_bytes());
    }
    #[inline]
    fn pdec(r: &mut PRd) -> Option<Self> {
        let n = r.len()?;
        String::from_utf8(r.take(n)?.to_vec()).ok()
    }
}

/// A `&'static str` read back: one leaked copy of each text, kept for the process
pub fn intern_static_str(s: &str) -> &'static str {
    static TABLE: std::sync::OnceLock<std::sync::Mutex<HashSet<&'static str>>> = std::sync::OnceLock::new();
    let mut t = TABLE.get_or_init(Default::default).lock().unwrap();
    if let Some(&x) = t.get(s) {
        return x;
    }
    let x: &'static str = Box::leak(s.to_string().into_boxed_str());
    t.insert(x);
    x
}

impl PEnc for &'static str {
    fn penc(&self, w: &mut Vec<u8>) {
        put_var(w, self.len() as u64);
        w.extend_from_slice(self.as_bytes());
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        let n = r.len()?;
        Some(intern_static_str(std::str::from_utf8(r.take(n)?).ok()?))
    }
}

/// A path's bytes as the platform keeps them: a Unix path's own; elsewhere (the playground's wasm32) its encoding,
/// read back as UTF-8
impl PEnc for std::path::PathBuf {
    fn penc(&self, w: &mut Vec<u8>) {
        let b = self.as_os_str().as_encoded_bytes();
        put_var(w, b.len() as u64);
        w.extend_from_slice(b);
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        let n = r.len()?;
        let b = r.take(n)?;
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Some(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(b)))
        }
        #[cfg(not(unix))]
        {
            Some(std::path::PathBuf::from(std::str::from_utf8(b).ok()?))
        }
    }
}

impl PEnc for std::num::NonZeroU32 {
    fn penc(&self, w: &mut Vec<u8>) {
        self.get().penc(w)
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        std::num::NonZeroU32::new(u32::pdec(r)?)
    }
}

impl PEnc for std::sync::atomic::AtomicBool {
    fn penc(&self, w: &mut Vec<u8>) {
        self.load(std::sync::atomic::Ordering::Relaxed).penc(w)
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        Some(std::sync::atomic::AtomicBool::new(bool::pdec(r)?))
    }
}

impl<T: PEnc> PEnc for Box<T> {
    fn penc(&self, w: &mut Vec<u8>) {
        (**self).penc(w)
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        T::pdec(r).map(Box::new)
    }
}

impl<T: PEnc> PEnc for std::sync::Arc<T> {
    fn penc(&self, w: &mut Vec<u8>) {
        (**self).penc(w)
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        T::pdec(r).map(std::sync::Arc::new)
    }
}

impl<T: PEnc> PEnc for std::ops::Range<T> {
    fn penc(&self, w: &mut Vec<u8>) {
        self.start.penc(w);
        self.end.penc(w);
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        let start = T::pdec(r)?;
        let end = T::pdec(r)?;
        Some(start..end)
    }
}

impl<T: PEnc> PEnc for std::sync::Mutex<T> {
    fn penc(&self, w: &mut Vec<u8>) {
        self.lock().unwrap().penc(w)
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        T::pdec(r).map(std::sync::Mutex::new)
    }
}

impl<T: PEnc> PEnc for std::sync::OnceLock<T> {
    fn penc(&self, w: &mut Vec<u8>) {
        self.get().penc_ref(w)
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        Some(match Option::<T>::pdec(r)? {
            Some(v) => std::sync::OnceLock::from(v),
            None => std::sync::OnceLock::new(),
        })
    }
}

/// An Option of a reference, written as the Option of the value is
trait PencRef {
    fn penc_ref(&self, w: &mut Vec<u8>);
}

impl<T: PEnc> PencRef for Option<&T> {
    fn penc_ref(&self, w: &mut Vec<u8>) {
        match self {
            None => w.push(0),
            Some(v) => {
                w.push(1);
                v.penc(w);
            }
        }
    }
}

impl<T: PEnc> PEnc for Option<T> {
    #[inline]
    fn penc(&self, w: &mut Vec<u8>) {
        self.as_ref().penc_ref(w)
    }
    #[inline]
    fn pdec(r: &mut PRd) -> Option<Self> {
        match r.u8()? {
            0 => Some(None),
            1 => Some(Some(T::pdec(r)?)),
            _ => None,
        }
    }
}

impl<T: PEnc> PEnc for Vec<T> {
    #[inline]
    fn penc(&self, w: &mut Vec<u8>) {
        put_var(w, self.len() as u64);
        for x in self {
            x.penc(w);
        }
    }
    #[inline]
    fn pdec(r: &mut PRd) -> Option<Self> {
        let n = r.len()?;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(T::pdec(r)?);
        }
        Some(v)
    }
}

impl<T: PEnc, const N: usize> PEnc for [T; N] {
    fn penc(&self, w: &mut Vec<u8>) {
        for x in self {
            x.penc(w);
        }
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        let v: Vec<T> = (0..N).map(|_| T::pdec(r)).collect::<Option<_>>()?;
        v.try_into().ok()
    }
}

impl<K: PEnc + Eq + Hash, V: PEnc, S: BuildHasher + Default> PEnc for HashMap<K, V, S> {
    fn penc(&self, w: &mut Vec<u8>) {
        put_var(w, self.len() as u64);
        put_var(w, self.capacity() as u64);
        for (k, v) in self {
            k.penc(w);
            v.penc(w);
        }
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        let n = r.len()?;
        let cap = usize::try_from(r.var()?).ok()?.max(n);
        let mut m = HashMap::with_capacity_and_hasher(cap.min(1 << 28), S::default());
        for _ in 0..n {
            let k = K::pdec(r)?;
            m.insert(k, V::pdec(r)?);
        }
        Some(m)
    }
}

impl<K: PEnc + Eq + Hash, S: BuildHasher + Default> PEnc for HashSet<K, S> {
    fn penc(&self, w: &mut Vec<u8>) {
        put_var(w, self.len() as u64);
        put_var(w, self.capacity() as u64);
        for k in self {
            k.penc(w);
        }
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        let n = r.len()?;
        let cap = usize::try_from(r.var()?).ok()?.max(n);
        let mut m = HashSet::with_capacity_and_hasher(cap.min(1 << 28), S::default());
        for _ in 0..n {
            m.insert(K::pdec(r)?);
        }
        Some(m)
    }
}

impl<K: PEnc + Ord, V: PEnc> PEnc for BTreeMap<K, V> {
    fn penc(&self, w: &mut Vec<u8>) {
        put_var(w, self.len() as u64);
        for (k, v) in self {
            k.penc(w);
            v.penc(w);
        }
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        let n = r.len()?;
        let mut m = BTreeMap::new();
        for _ in 0..n {
            let k = K::pdec(r)?;
            m.insert(k, V::pdec(r)?);
        }
        Some(m)
    }
}

impl<K: PEnc + Ord> PEnc for BTreeSet<K> {
    fn penc(&self, w: &mut Vec<u8>) {
        put_var(w, self.len() as u64);
        for k in self {
            k.penc(w);
        }
    }
    fn pdec(r: &mut PRd) -> Option<Self> {
        let n = r.len()?;
        let mut m = BTreeSet::new();
        for _ in 0..n {
            m.insert(K::pdec(r)?);
        }
        Some(m)
    }
}

macro_rules! penc_tuple {
    ($($t:ident $i:tt),+) => {
        impl<$($t: PEnc),+> PEnc for ($($t,)+) {
            #[inline]
            fn penc(&self, w: &mut Vec<u8>) {
                $( self.$i.penc(w); )+
            }
            #[inline]
            fn pdec(r: &mut PRd) -> Option<Self> {
                Some(($($t::pdec(r)?,)+))
            }
        }
    };
}
penc_tuple!(A 0);
penc_tuple!(A 0, B 1);
penc_tuple!(A 0, B 1, C 2);
penc_tuple!(A 0, B 1, C 2, D 3);
penc_tuple!(A 0, B 1, C 2, D 3, E 4);
penc_tuple!(A 0, B 1, C 2, D 3, E 4, F 5);
penc_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
penc_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
