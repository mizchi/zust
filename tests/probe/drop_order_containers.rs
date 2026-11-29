// std's containers drop their elements front to back: VecDeque (also wrapped around its buffer, and by truncate /
// clear), LinkedList, the elements a vec::IntoIter has not given, Box<[T]>, BinaryHeap's buffer, BTreeMap / BTreeSet
// in key order, an Rc's or Arc's Vec when the last one goes, and Vec::splice's removed elements, then the Vec (#446)
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, LinkedList, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

struct P(u8);
impl Drop for P {
    fn drop(&mut self) {
        print!("{} ", self.0);
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Q(u8);
impl Drop for Q {
    fn drop(&mut self) {
        print!("q{} ", self.0);
    }
}

fn main() {
    // VecDeque: front to back, also when the elements wrap around the buffer's end
    {
        let mut d = VecDeque::new();
        d.push_back(P(2));
        d.push_back(P(3));
        d.push_front(P(1));
    }
    println!("| VecDeque");
    {
        let mut d = VecDeque::new();
        for i in 1..=5 {
            d.push_back(P(i));
        }
        d.truncate(2);
        print!("/ ");
    }
    println!("| VecDeque::truncate");
    {
        let mut d = VecDeque::new();
        d.push_back(P(3));
        d.push_front(P(2));
        d.push_front(P(1));
        d.clear();
        print!("/ ");
    }
    println!("| VecDeque::clear");
    {
        let mut l = LinkedList::new();
        l.push_back(P(2));
        l.push_back(P(3));
        l.push_front(P(1));
    }
    println!("| LinkedList");
    // vec::IntoIter: the elements not taken, in order
    {
        let mut it = vec![P(1), P(2), P(3), P(4), P(5)].into_iter();
        it.next();
        it.next_back();
        print!("/ ");
    }
    println!("| IntoIter");
    {
        let it = vec![P(1), P(2), P(3)].into_iter();
        drop(it);
    }
    println!("| IntoIter untouched");
    // Box<[T]>
    {
        let _b: Box<[P]> = vec![P(1), P(2), P(3)].into_boxed_slice();
    }
    println!("| Box<[P]>");
    // BinaryHeap: its buffer front to back (std's sift order: 3 1 2)
    {
        let mut h = BinaryHeap::new();
        h.push(Q(1));
        h.push(Q(3));
        h.push(Q(2));
    }
    println!("| BinaryHeap");
    // BTreeMap / BTreeSet: in key order
    {
        let mut m = BTreeMap::new();
        m.insert(3, P(3));
        m.insert(1, P(1));
        m.insert(2, P(2));
    }
    println!("| BTreeMap");
    {
        let mut s = BTreeSet::new();
        s.insert(Q(3));
        s.insert(Q(1));
        s.insert(Q(2));
    }
    println!("| BTreeSet");
    // Rc<Vec<T>>: the Vec in index order, when the last Rc goes
    {
        let r = Rc::new(vec![P(1), P(2), P(3)]);
        let r2 = r.clone();
        drop(r);
        print!("/ ");
        drop(r2);
    }
    println!("| Rc<Vec<P>>");
    {
        let a = Arc::new(vec![P(1), P(2), P(3)]);
        drop(a);
    }
    println!("| Arc<Vec<P>>");
    // Vec::splice: the removed elements not taken, then the Vec
    {
        let mut v = vec![P(1), P(2), P(3), P(4)];
        {
            let mut s = v.splice(1..3, vec![P(5), P(6), P(7)]);
            s.next();
            print!("/ ");
        }
        print!("/ ");
    }
    println!("| splice");
    {
        let mut v = vec![P(1), P(2), P(3), P(4), P(5)];
        v.splice(1..4, vec![P(6)]);
        print!("/ ");
    }
    println!("| splice dropped at once");
}
