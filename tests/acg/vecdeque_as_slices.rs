use std::collections::VecDeque;

fn show(deque: &VecDeque<i32>) {
    let (front, back) = deque.as_slices();
    print!("{}:", front.len() + back.len());
    for value in front {
        print!(" {value}");
    }
    for value in back {
        print!(" {value}");
    }
    println!();
}

fn main() {
    let mut deque = VecDeque::new();
    show(&deque);
    deque.reserve(4);
    for value in 1..=4 {
        deque.push_back(value);
    }
    show(&deque);
    deque.pop_front();
    deque.pop_front();
    deque.push_back(5);
    deque.push_back(6);
    show(&deque);
    deque.make_contiguous();
    show(&deque);

    let mut units = VecDeque::new();
    units.push_back(());
    units.push_front(());
    let (front, back) = units.as_slices();
    println!("units {}", front.len() + back.len());
}
