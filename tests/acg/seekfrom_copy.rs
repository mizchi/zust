use std::io::SeekFrom;
#[derive(Debug, Clone, Copy)]
enum SeekState {
    Init,
    Start(SeekFrom),
    Pending,
}
fn main() {
    let a = SeekState::Start(SeekFrom::End(-3));
    let b = a;
    println!("{:?} {:?} {:?} {:?}", a, b, SeekState::Init, SeekState::Pending);
    let s = SeekFrom::Start(7);
    let t = s;
    println!("{:?} {} {}", s, s == t, SeekFrom::Current(1) == SeekFrom::Current(2));
    let u = s.clone();
    println!("{:?}", u);
}
