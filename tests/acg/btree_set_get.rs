use std::borrow::Borrow;
use std::cell::RefCell;
use std::collections::BTreeSet;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Task(u32, u32);
impl Borrow<u32> for Task {
    fn borrow(&self) -> &u32 { &self.0 }
}

fn queue(tasks: &RefCell<BTreeSet<Task>>, order: u32) -> u32 {
    let mut tasks = tasks.borrow_mut();
    match tasks.get(&order) {
        Some(task) => task.1,
        None => {
            tasks.insert(Task(order, 17));
            0
        }
    }
}

fn main() {
    let tasks = RefCell::new(BTreeSet::new());
    println!("{} {}", queue(&tasks, 2), queue(&tasks, 2));
    let mut numbers = BTreeSet::new();
    numbers.insert(9);
    numbers.insert(5);
    println!("{} {}", numbers.get(&5).unwrap(), numbers.get(&6).is_none());

    let mut names = BTreeSet::new();
    names.insert(String::from("first"));
    println!("{}", names.get("first").unwrap());
}
