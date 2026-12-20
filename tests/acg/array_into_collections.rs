use std::collections::*;
fn main() {
    let a: HashSet<i32> = [1].into();
    let b: HashMap<&str, i32> = [("a", 1)].into();
    let c: BTreeMap<&str, i32> = [("a", 2)].into();
    let d: BTreeSet<i32> = [3].into();
    let e: VecDeque<i32> = [4].into();
    let f: BinaryHeap<i32> = [5].into();
    let g: LinkedList<i32> = [6].into();
    println!("{a:?} {b:?} {c:?} {d:?} {e:?} {f:?} {g:?}");
    println!("{}", String::from_iter(vec!['a', 'b']));
}
