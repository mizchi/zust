// `&mut T == &T` (std's PartialEq<&B> for &mut A) and a key the predicate of `iter_mut().find(..)` borrows, moved
// after it (heapless's index_map and linear_map)
#[derive(PartialEq, Clone, Copy, Debug)]
struct Pos {
    v: u32,
}
impl Pos {
    fn none() -> Self {
        Pos { v: 0xFFFF }
    }
    fn is_none(&mut self) -> bool {
        self == &Self::none()
    }
}
fn insert(buf: &mut Vec<(String, u32)>, key: String, mut value: u32) -> Option<u32> {
    if let Some((_, v)) = buf.iter_mut().find(|(k, _)| *k == key) {
        std::mem::swap(v, &mut value);
        return Some(value);
    }
    buf.push((key, value));
    None
}
fn has(buf: &mut Vec<(String, u32)>, key: String) -> bool {
    let found = buf.iter_mut().any(|e| e.0 == key) || buf.iter_mut().position(|e| e.0 == key).is_some();
    buf.push((key, 0));
    found
}
fn main() {
    let mut p = Pos { v: 1 };
    let mut q = Pos::none();
    println!("{} {} {}", p.is_none(), q.is_none(), &mut p != &Pos::none());
    let mut b = vec![];
    println!("{:?}", insert(&mut b, "a".into(), 1));
    println!("{:?}", insert(&mut b, "a".into(), 2));
    println!("{}", has(&mut b, "a".into()));
    println!("{:?}", b);
    let n: isize = 2;
    println!("{} {}", n.wrapping_sub_unsigned(5), i8::MIN.wrapping_sub_unsigned(1));
    println!("{}", (-4i32).wrapping_add_unsigned(u32::MAX));
}
