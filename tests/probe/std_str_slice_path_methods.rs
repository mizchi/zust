// More std methods the prelude gained for the std API coverage: str's prefix / range methods, String's UTF-16, slices,
// paths and env, fmt builders, IoSlice
use std::cell::RefCell;
use std::fmt;
use std::io::IoSlice;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

struct Pair(Vec<i32>);

impl fmt::Debug for Pair {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_list().entries(self.0.iter()).finish()?;
        f.debug_set().entry(&1).finish_non_exhaustive()?;
        f.debug_map().key(&"k").value(&2).finish()
    }
}

fn strs() {
    println!("{} {} {:?}", "xxab".trim_prefix('x'), "a.rs".trim_suffix(".rs"), "[a]".strip_circumfix('[', ']'));
    let s = "hello world";
    println!("{:?} {:?}", s.substr_range(&s[6..]), s.substr_range("world"));
    let mut t = String::from("abcd");
    if let Some(m) = t.as_mut_str().get_mut(1..3) {
        m.make_ascii_uppercase();
    }
    let (a, b) = t.as_mut_str().split_at_mut(2);
    a.make_ascii_lowercase();
    b.make_ascii_uppercase();
    let past_end = t.as_mut_str().split_at_mut_checked(9).is_none();
    println!("{} {}", t, past_end);
    println!("{:?} {:?}", String::from_utf16le(&[104, 0, 105, 0]), String::from_utf16be(&[0, 104, 0, 105]));
    println!("{} {}", String::from_utf16le_lossy(&[104, 0, 0, 0xd8]), String::from_utf16be_lossy(&[0, 104, 0]));
    println!("{}", String::from_utf8_lossy_owned(vec![104, 0xff, 105]));
    let e = String::from_utf8(vec![0xc3, 0x28]).unwrap_err();
    let bytes = e.as_bytes().to_vec();
    println!("{:?} {}", bytes, e.into_utf8_lossy());
    let mut ci = "aé".char_indices();
    ci.next();
    println!("{}", ci.offset());
}

fn values() {
    let c: ControlFlow<i32, &str> = ControlFlow::Break(3);
    println!("{:?} {:?}", c.break_ok(), ControlFlow::<i32, &str>::Continue("go").continue_ok());
    println!("{:?}", (2..=5).into_inner());
    let l = std::alloc::Layout::new::<u32>();
    println!("{:?}", l.repeat(3).map(|(l, stride)| (l.size(), stride)));
    println!("{}", std::any::type_name_of_val(&1u8));
    println!("{}", std::hint::select_unpredictable(true, "yes", "no"));
    let cell = RefCell::new(5);
    println!("{:?}", unsafe { cell.try_borrow_unguarded() });
    let mut buf = std::num::NumBuffer::<u32>::new();
    println!("{}", 1234u32.format_into(&mut buf));
    println!("{:?}", Pair(vec![1, 2]));
    println!("{}", fmt::from_fn(|f| write!(f, "<{}>", 7)));
}

fn slices() {
    let mut v = [5, 1, 4, 2, 3];
    let (lo, mid, hi) = v.select_nth_unstable(2);
    lo.sort();
    hi.sort();
    println!("{:?} {} {:?}", lo, mid, hi);
    let w = [10, 20, 30];
    println!("{:?} {:?}", w.element_offset(&w[2]), w.subslice_range(&w[1..]));
    let mut x = [1, 2, 3, 4];
    if let Ok([a, b]) = x.get_disjoint_mut([0, 3]) {
        std::mem::swap(a, b);
    }
    let overlap = x.get_disjoint_mut([1, 1]).is_err();
    println!("{:?} {:?}", x, overlap);
    println!("{:?} {:?}", x.as_array::<4>(), x.as_array::<3>());
    let mut r: &[i32] = &x;
    let first = r.split_off_first();
    println!("{:?} {:?}", first, r);
    println!("{:?}", [[1, 2], [3, 4]].as_flattened());
    let mut bytes = *b"ab\n";
    bytes.make_ascii_uppercase();
    println!("{}", bytes.escape_ascii());
}

fn paths() {
    let mut p = PathBuf::from("a/b.tar");
    let added = p.add_extension("gz");
    println!("{} {}", added, p.display());
    println!("{:?} {:?}", Path::new("a/b.tar.gz").file_prefix(), Path::new("x.c").with_added_extension("o"));
    println!("{} {}", Path::new("/a").has_root(), Path::new("a").has_root());
    let joined = std::env::join_paths(vec!["/bin", "/usr/bin"]).unwrap();
    println!("{:?}", joined);
    println!("{:?}", std::env::split_paths(&joined).collect::<Vec<_>>());
    println!("{}", std::env::join_paths(vec!["a:b"]).is_err());
    let mut cmd = std::process::Command::new("true");
    cmd.env("K", "V").env_remove("R");
    println!("{:?}", cmd.get_envs().collect::<Vec<_>>());
}

fn io() {
    let a = *b"abc";
    let mut one = IoSlice::new(&a);
    one.advance(1);
    println!("{:?}", &*one);
}

// (an empty pattern from the end, a range's `&mut self` method of a trait, a capacity past what can be allocated)
fn edges() {
    println!("{:?} {:?}", "aé".rmatches("").collect::<Vec<_>>(), "aé".rmatch_indices("").collect::<Vec<_>>());
    println!("{:?} {:?}", "aéb".rsplit_terminator("").collect::<Vec<_>>(), "".rsplit_terminator("").collect::<Vec<_>>());
    let (mut a, mut b) = ([1, 2, 3], [4, 5]);
    a[1..].swap_with_slice(&mut b);
    println!("{:?} {:?}", a, b);
    let mut m: std::collections::HashMap<u8, u8> = std::collections::HashMap::new();
    let mut d: std::collections::VecDeque<u8> = std::collections::VecDeque::new();
    println!("{} {} {}", m.try_reserve(usize::MAX).is_err(), d.try_reserve(usize::MAX).is_err(), d.try_reserve(2).is_ok());
    let mut s = String::from("ab");
    let (whole, from_one) = (s.as_mut_str().get_mut(..=usize::MAX).is_none(), s.as_mut_str().get_mut(1..=usize::MAX).is_none());
    println!("{} {} {:?}", whole, from_one, s.as_mut_str().get_mut(..=0));
    let mut ms: std::str::Matches<'_, char> = "a,b,c".matches(',');
    let mut mi: std::str::MatchIndices<'_, char> = "a,b".match_indices(',');
    println!("{:?} {:?} {:?}", ms.next(), ms.count(), mi.next());
    // (an Rc's Weak and a CStr's CString, neither named: the raw conversions all the same)
    let rc = std::rc::Rc::new(5);
    let raw = std::rc::Rc::downgrade(&rc).into_raw();
    let owned = std::ffi::CStr::from_bytes_with_nul(b"hi\0").unwrap().to_owned();
    let craw = owned.into_raw();
    println!("{} {}", unsafe { *raw }, unsafe { *craw } as u8 as char);
}

fn main() {
    strs();
    values();
    slices();
    paths();
    io();
    edges();
}
