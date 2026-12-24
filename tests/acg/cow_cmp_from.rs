// Cow's comparisons with the borrowed and owned forms, its order and hash, and its From impls
use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::ffi::{CStr, CString, OsStr, OsString};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

fn hash_of<T: Hash>(t: &T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

fn main() {
    // Cow<[T]> against slices, Vecs and another Cow<[T]>
    let a: Cow<[i32]> = Cow::Borrowed(&[1, 2, 3]);
    let b: Cow<[i32]> = Cow::Owned(vec![1, 2, 3]);
    let s: &[i32] = &[1, 2, 3];
    let mut m = [1, 2, 4];
    let ms: &mut [i32] = &mut m;
    println!("{} {} {} {}", a == b, a == s, b == vec![1, 2, 3], a == ms);
    println!("{}", b != vec![3, 2, 1]);
    let c: Cow<[i32]> = vec![4, 5].into_iter().collect();
    println!("{:?} {}", c, matches!(c, Cow::Owned(_)));

    // Cow of a sized value: equality, order and hash
    let x: Cow<i32> = Cow::Owned(3);
    let y: Cow<i32> = Cow::Borrowed(&3);
    let z: Cow<i32> = Cow::Owned(5);
    println!("{} {} {:?} {:?}", x == y, x < z, x.cmp(&z), x.partial_cmp(&y));
    println!("{}", hash_of(&x) == hash_of(&y));
    let mut set = HashSet::new();
    set.insert(x.clone());
    set.insert(y.clone());
    set.insert(z.clone());
    println!("{}", set.len());

    // Cow<OsStr> against strs, Strings and PathBufs, and its order
    let o: Cow<OsStr> = Cow::Borrowed(OsStr::new("abc"));
    println!("{} {}", o == *OsStr::new("abc"), o == OsString::from("abc"));
    println!("{} {}", o == PathBuf::from("abc"), o < *OsStr::new("abd"));
    println!("{:?}", o.partial_cmp(OsStr::new("abb")));

    // Cow<Path>: comparisons and From
    let p: Cow<Path> = Path::new("/tmp/x").into();
    let q: Cow<Path> = PathBuf::from("/tmp/x").into();
    let yb = PathBuf::from("/tmp/y");
    let r: Cow<Path> = (&yb).into();
    println!("{} {} {}", p == q, p == *Path::new("/tmp/x"), r == PathBuf::from("/tmp/y"));
    println!("{:?} {:?} {:?}", p.partial_cmp(&PathBuf::from("/tmp/y")), matches!(q, Cow::Owned(_)), r);

    // Cow<CStr>: comparisons and From
    let cs = CString::new("hi").unwrap();
    let k: Cow<CStr> = cs.as_c_str().into();
    let l: Cow<CStr> = (&cs).into();
    let n: Cow<CStr> = CString::new("hi").unwrap().into();
    println!("{} {} {}", k == *cs.as_c_str(), l == cs, n == cs.as_c_str());
    println!("{:?} {:?} {}", k, n, matches!(n, Cow::Owned(_)));
}
