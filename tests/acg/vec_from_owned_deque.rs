use std::collections::VecDeque;

fn main() {
    let mut deque = VecDeque::with_capacity(3);
    deque.push_back(String::from("discarded"));
    deque.push_back(String::from("first"));
    deque.push_back(String::from("second"));
    drop(deque.pop_front().unwrap());
    deque.push_back(String::from("third"));

    let values = Vec::from(deque);
    println!("{} {} {} {}", values[0], values[1], values[2], values.len());
}
