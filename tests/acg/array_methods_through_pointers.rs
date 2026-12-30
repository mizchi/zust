// An array's and its slice's methods on an Rc, an Arc, a `&Box` and a guard of the array: on what the pointer points to.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

struct Grid {
    row: Rc<[u8; 4]>,
    text: Arc<[String; 2]>,
    boxed: Box<[i32; 3]>,
    cut: Arc<Box<[u16]>>,
}

impl Grid {
    fn sizes(&self) -> [usize; 4] {
        [self.row.len(), self.text.len(), self.boxed.len(), self.cut.len()]
    }
    fn longest(&self) -> usize {
        self.text.iter().map(|t| t.len()).max().unwrap_or(0)
    }
}

fn of_box(b: &Box<[i32; 3]>) -> (usize, Option<&i32>, bool, Vec<i32>) {
    (b.len(), b.last(), b.contains(&2), b.to_vec())
}

fn sorted(b: &mut Box<[i32; 3]>) -> [i32; 3] {
    b.sort();
    b.swap(0, 2);
    b.map(|x| x * 2)
}

fn main() {
    let g = Grid {
        row: Rc::new([3, 1, 4, 1]),
        text: Arc::new(["a".to_string(), "bcd".to_string()]),
        boxed: Box::new([5, 2, 7]),
        cut: Arc::new(vec![1, 2, 3, 4, 5].into_boxed_slice()),
    };
    println!("{:?} {}", g.sizes(), g.longest());
    println!("{:?} {:?} {:?}", g.row.first(), g.row.get(9), g.row.split_at(1));
    println!("{:?} {:?}", g.row.map(|x| x + 1), g.row.each_ref().map(|x| *x as u32 * 100));
    println!("{:?} {} {:?}", g.row.as_slice(), g.row.is_empty(), g.row.iter().rev().collect::<Vec<_>>());
    println!("{:?} {:?}", g.row.starts_with(&[3, 1]), g.row.binary_search(&9));
    println!("{:?} {:?}", g.text.first().map(|s| s.as_str()), g.text.concat());
    println!("{:?} {:?}", g.cut.last(), g.cut.chunks(2).map(|c| c.len()).collect::<Vec<_>>());
    println!("{:?}", of_box(&g.boxed));
    let mut b = Box::new([5, 2, 7]);
    println!("{:?} {:?}", sorted(&mut b), b);
    let c = RefCell::new([9u8, 8, 7]);
    c.borrow_mut().sort();
    println!("{} {:?} {:?}", c.borrow().len(), c.borrow().first(), c.borrow().to_vec());
    let mut own = Rc::new([1u8, 2]);
    Rc::make_mut(&mut own).reverse();
    println!("{:?} {}", own, own.map(|x| x as u32 * 1000).len());

    // a copy of an array or a Vec by `clone` / `to_owned`, then a method of it
    let words = vec!["b".to_string(), "a".to_string()];
    let mut copy = words.to_owned();
    copy.sort();
    let pair = [String::from("p"), String::from("q")];
    let both = pair.clone().map(|s| s + "!");
    println!("{copy:?} {words:?} {both:?} {}", pair.clone().len());
}
