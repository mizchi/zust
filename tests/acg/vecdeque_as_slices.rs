use std::collections::VecDeque;
use std::io::Read;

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

    let mut chunks = VecDeque::new();
    chunks.push_back(vec![1u8, 2, 3]);
    let mut buffer = [0u8; 4];
    assert_eq!((&chunks[0][1..]).read(&mut buffer[2..]).unwrap(), 2);
    assert_eq!(buffer, [0, 0, 2, 3]);
}
