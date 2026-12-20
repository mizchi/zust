// std's impls and methods that a program's everyday code calls: `flatten` and `flat_map` over references to std's
// collections other than a Vec, a slice or an array (`&Option<T>`, `&Result<T, E>`, `&VecDeque<T>`, `&HashMap<K, V>`,
// `&mut Vec<T>` from a map's `values_mut()`), `for x in &opt` and `for x in &mut opt`, a HashSet's `is_superset` and
// `is_disjoint`, the integers' `ilog`, `checked_ilog*`, `midpoint`, `saturating_div`, `checked_next_multiple_of` and
// `checked_isqrt`, `x.into()` of a generic fn's `T: Into<f64>`, the set operators of references written unspaced
// (`a|b`), and a deque's rotations by more than half its length
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

fn mean<T: Into<f64> + Copy>(xs: &[T]) -> f64 {
    let mut s = 0.0;
    for &x in xs {
        let v: f64 = x.into();
        s += v;
    }
    s / xs.len() as f64
}

fn total<T: Copy + Into<f64>>(xs: &[T]) -> f64 {
    xs.iter().map(|&x| x.into()).sum()
}

fn main() {
    // flatten of references to Options, Results and deques
    let opts = vec![Some(1), None, Some(3)];
    let s: i32 = opts.iter().flatten().sum();
    let kept: Vec<i32> = opts.into_iter().map(|o| o.unwrap_or(0)).collect();
    println!("{} {:?}", s, kept);
    let rs: Vec<Result<u8, String>> = vec![Ok(1), Err("x".into()), Ok(2)];
    println!("{:?}", rs.iter().flatten().collect::<Vec<_>>());
    let qs = vec![VecDeque::from([1u16, 2]), VecDeque::from([3])];
    println!("{:?} {}", qs.iter().flatten().copied().collect::<Vec<_>>(), qs.iter().flat_map(|q| q).count());
    let maps = vec![HashMap::from([("a", 1u32)]), HashMap::from([("b", 2)])];
    let mut pairs: Vec<(&str, u32)> = maps.iter().flatten().map(|(k, v)| (*k, *v)).collect();
    pairs.sort();
    println!("{:?}", pairs);
    let tree = vec![BTreeMap::from([(1u8, 'x'), (2, 'y')])];
    println!("{:?}", tree.iter().flatten().collect::<Vec<_>>());

    // writes through `&mut Vec<T>` items and `for x in &mut opt`
    let mut m: HashMap<&str, Vec<u32>> = HashMap::new();
    m.insert("a", vec![1, 2]);
    for v in m.values_mut().flatten() {
        *v *= 10;
    }
    let mut grid = vec![vec![1, 2], vec![3]];
    for x in grid.iter_mut().flatten() {
        *x += 1;
    }
    let mut p = Some(1);
    for x in &mut p {
        *x += 1;
    }
    let mut r: Result<u8, ()> = Ok(4);
    for x in &mut r {
        *x *= 2;
    }
    println!("{:?} {:?} {:?} {:?}", m["a"], grid, p, r);
    // `for x in &opt`, and of an `&Option` held in a name
    let o = Some(5u8);
    let held = &o;
    let mut seen = 0;
    for x in &o {
        seen += x;
    }
    for x in held {
        seen += x;
    }
    println!("{seen}");

    // a HashSet's is_superset and is_disjoint
    let a: HashSet<i32> = [1, 2, 3, 4].into_iter().collect();
    let b: HashSet<i32> = [3, 4].into_iter().collect();
    let c: HashSet<i32> = [9].into_iter().collect();
    println!("{} {} {} {}", a.is_superset(&b), b.is_superset(&a), a.is_disjoint(&c), a.is_disjoint(&b));

    // the integers' logarithms
    println!("{} {} {} {}", 1000u32.ilog(10), 81i64.ilog(3), 255u8.ilog2(), 99_999u64.ilog10());
    println!("{:?} {:?} {:?} {:?}", 0u32.checked_ilog2(), 8u16.checked_ilog2(), (-4i32).checked_ilog10(), 5u32.checked_ilog(1));
    println!("{:?} {:?}", 64u128.checked_ilog(4), i8::MAX.checked_ilog(2));
    // midpoint, saturating_div, checked_next_multiple_of, checked_isqrt
    println!("{} {} {} {}", 7u8.midpoint(10), u64::MAX.midpoint(u64::MAX - 2), (-7i32).midpoint(2), i16::MIN.midpoint(i16::MAX));
    println!("{} {} {}", i32::MIN.saturating_div(-1), (-9i8).saturating_div(2), 17u32.saturating_div(5));
    println!("{:?} {:?} {:?}", 13u32.checked_next_multiple_of(5), 250u8.checked_next_multiple_of(7), 3u64.checked_next_multiple_of(0));
    println!("{:?} {:?} {:?}", 17i32.checked_isqrt(), (-1i64).checked_isqrt(), i8::MAX.checked_isqrt());

    // a generic fn's `T: Into<f64>`
    let fs = [1.5f32, 2.5];
    let us = [1u8, 2, 6];
    println!("{} {} {} {}", mean(&fs), mean(&us), total(&fs), total(&[3i32, -1]));

    // the set operators of references, unspaced
    let (x, y): (BTreeSet<u8>, BTreeSet<u8>) = ([1, 2, 3].into(), [2, 4].into());
    let (rx, ry) = (&x, &y);
    println!("{:?} {:?} {:?} {:?}", rx|ry, rx&ry, rx-ry, rx^ry);

    // a deque's rotations, each way, by more and by less than half its length
    let mut d: VecDeque<u8> = (0..7).collect();
    d.rotate_left(6);
    println!("{d:?}");
    d.rotate_right(5);
    println!("{d:?}");
    d.rotate_left(2);
    d.rotate_right(1);
    d.rotate_left(0);
    println!("{d:?} {:?} {:?}", d.front(), d.back());
}
