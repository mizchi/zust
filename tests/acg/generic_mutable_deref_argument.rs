use std::sync::Mutex;

struct Frame<T>(T);
struct Buffer<T>(Vec<T>);

fn handle<T>(buffer: &mut Buffer<Frame<T>>, item: T) -> usize {
    buffer.0.push(Frame(item));
    buffer.0.len()
}

fn update<T>(buffer: &Mutex<Buffer<Frame<T>>>, item: T) -> usize {
    let mut guard = buffer.lock().unwrap();
    handle(&mut guard, item)
}

fn main() {
    let buffer = Mutex::new(Buffer(Vec::new()));
    assert_eq!(update(&buffer, String::from("payload")), 1);
    assert_eq!(buffer.lock().unwrap().0[0].0, "payload");
}
