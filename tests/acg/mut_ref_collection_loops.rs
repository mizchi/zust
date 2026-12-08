// `for` over `&mut` maps (a `&mut` parameter, `&mut m`) and `into_iter` of a `&mut Vec`: the loop and the method
// call take the collections' `iter_mut`, which no word of the source names
use std::collections::{BTreeMap, HashMap};

fn bump(m: &mut HashMap<u8, u32>) {
    for (_, v) in m {
        *v += 10;
    }
}

fn bump_tree(m: &mut BTreeMap<u8, u32>) {
    for (k, v) in m {
        *v += *k as u32;
    }
}

fn triple(mut m: HashMap<u8, u32>) -> HashMap<u8, u32> {
    for (_, v) in &mut m {
        *v *= 3;
    }
    m
}

fn double(v: &mut Vec<u32>) -> usize {
    let it = v.into_iter();
    let mut n = 0;
    for x in it {
        *x *= 2;
        n += 1;
    }
    n
}

fn main() {
    let mut m = HashMap::new();
    m.insert(1u8, 1u32);
    bump(&mut m);
    println!("{:?}", m);
    println!("{:?}", triple(m));
    let mut t = BTreeMap::new();
    t.insert(2u8, 5u32);
    t.insert(3u8, 7u32);
    bump_tree(&mut t);
    println!("{:?}", t);
    let mut v = vec![1u32, 2, 3];
    let n = double(&mut v);
    println!("{} {:?}", n, v);
}
