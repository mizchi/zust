use std::io::IsTerminal;
fn main() {
    let guard = std::io::stderr().lock();
    std::thread::spawn(move || guard.is_terminal()).join().unwrap();
}
