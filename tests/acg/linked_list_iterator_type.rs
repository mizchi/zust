use std::collections::{LinkedList, VecDeque, linked_list::Iter};
use std::slice;

struct Item(u32);
trait Kind { fn kind(&self) -> u8; }
impl Kind for Iter<'_, Item> { fn kind(&self) -> u8 { 1 } }
impl Kind for slice::Iter<'_, Item> { fn kind(&self) -> u8 { 2 } }

fn list_iter(list: &LinkedList<Item>) -> Iter<'_, Item> { list.iter() }

fn main() {
    let mut list = LinkedList::new();
    for number in [4, 5, 6] { list.push_back(Item(number)); }
    let slice = [Item(7)];
    let mut it = list_iter(&list);
    let mut saved = it.clone();
    println!("{} {} {} {} {}", it.kind(), slice.iter().kind(), it.next().unwrap().0, it.next_back().unwrap().0, it.len());
    let mut deque = VecDeque::new();
    deque.push_back(Item(8));
    let mut deque_saved = deque.iter().clone();
    println!("{} {} {}", saved.next().unwrap().0, it.next().unwrap().0, deque_saved.next().unwrap().0);
}
