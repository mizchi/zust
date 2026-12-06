// (the iterator is Send when its closure is, whatever its items are: std's `RepeatWith<F>`)
fn main() {
    let it = std::iter::repeat_with(|| std::rc::Rc::new(1u8));
    let h = std::thread::spawn(move || it.take(3).map(|r| *r as usize).sum::<usize>());
    println!("{}", h.join().unwrap());
}
