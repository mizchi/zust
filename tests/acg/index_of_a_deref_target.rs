// An index of a value whose Deref target has the Index: a program's `impl Deref for View` to a `Grid` with
// `impl Index<usize>` / `IndexMut`, a RefCell's `RefMut`, a Mutex's guard, a chain of generic Derefs, and a range of
// a Deref to a String or a Vec.
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ops::{Deref, DerefMut, Index, IndexMut};
use std::sync::Mutex;

struct Grid {
    w: usize,
    cells: Vec<u8>,
}

impl Index<(usize, usize)> for Grid {
    type Output = u8;
    fn index(&self, (x, y): (usize, usize)) -> &u8 {
        &self.cells[y * self.w + x]
    }
}

impl IndexMut<(usize, usize)> for Grid {
    fn index_mut(&mut self, (x, y): (usize, usize)) -> &mut u8 {
        &mut self.cells[y * self.w + x]
    }
}

struct View<'a> {
    g: &'a Grid,
}

impl<'a> Deref for View<'a> {
    type Target = Grid;
    fn deref(&self) -> &Grid {
        self.g
    }
}

struct Owned(Grid);

impl Deref for Owned {
    type Target = Grid;
    fn deref(&self) -> &Grid {
        &self.0
    }
}

impl DerefMut for Owned {
    fn deref_mut(&mut self) -> &mut Grid {
        &mut self.0
    }
}

struct V<T>(T);

impl<T> Deref for V<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for V<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

struct Name(String);

impl Deref for Name {
    type Target = String;
    fn deref(&self) -> &String {
        &self.0
    }
}

struct Db(HashMap<String, u32>);

impl Deref for Db {
    type Target = HashMap<String, u32>;
    fn deref(&self) -> &HashMap<String, u32> {
        &self.0
    }
}

fn corner(v: &View) -> u8 {
    v[(1, 1)]
}

fn bump(o: &mut Owned) -> &mut u8 {
    &mut o[(0, 1)]
}

fn main() {
    let g = Grid { w: 2, cells: vec![1, 2, 3, 4] };
    let v = View { g: &g };
    println!("{} {} {}", v[(0, 0)], corner(&v), v.cells.len());

    let mut o = Owned(Grid { w: 2, cells: vec![5, 6, 7, 8] });
    o[(1, 0)] = 60;
    o[(1, 1)] += 1;
    *bump(&mut o) *= 2;
    println!("{:?}", o.cells);

    let c = RefCell::new(Grid { w: 1, cells: vec![9, 10] });
    c.borrow_mut()[(0, 1)] = 11;
    println!("{} {}", c.borrow()[(0, 0)], c.borrow()[(0, 1)]);

    let m = Mutex::new(VecDeque::from(vec![3u8, 4]));
    m.lock().unwrap()[0] += 1;
    println!("{:?}", m.lock().unwrap());

    let mut w = V(V(Grid { w: 1, cells: vec![12] }));
    w[(0, 0)] = 13;
    let nested = V(V(vec![14u8, 15, 16]));
    println!("{} {} {:?}", w[(0, 0)], nested[2], &nested[1..]);

    let n = Name("hello".to_string());
    let s = V(V(String::from("world")));
    println!("{} {} {}", &n[1..3], &s[..2], n.to_uppercase());

    let db = Db([("a".to_string(), 1)].into_iter().collect());
    let t = RefCell::new(BTreeMap::from([(1, "x".to_string())]));
    println!("{} {}", db["a"], t.borrow()[&1].len());
}
