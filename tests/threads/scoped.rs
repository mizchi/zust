use std::thread;
fn main() {
    let mut v = vec![1i32, 2, 3];
    thread::scope(|s| {
        s.spawn(|| v.push(4));
    });
    println!("{:?}", v);
    let n = thread::scope(|s| {
        let h = s.spawn(|| v.iter().sum::<i32>());
        h.join().unwrap()
    });
    println!("{}", n);
    let a = [1, 2];
    thread::scope(|s| {
        let h = thread::Builder::new()
            .name("counter".into())
            .spawn_scoped(s, || a.len())
            .unwrap();
        println!("{:?}", h.thread().name());
        let _ = h.is_finished();
        println!("{}", h.join().unwrap());
    });
    thread::scope(|s| {
        let failed = s.spawn(|| panic!("child panic"));
        println!("{}", failed.join().is_err());
    });
}
