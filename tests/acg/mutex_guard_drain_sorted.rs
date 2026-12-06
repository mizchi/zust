use std::sync::Mutex;

struct Shared {
    cores: Mutex<Vec<Box<u32>>>,
    want: usize,
}

// (a MutexGuard's Vec drained, sorted and taken through the guard's `deref_mut`)
fn shutdown(s: &Shared, core: Box<u32>) -> u32 {
    let mut cores = s.cores.lock().unwrap();
    cores.push(core);
    if cores.len() != s.want {
        return 0;
    }
    cores.sort();
    let mut sum = 0;
    for c in cores.drain(..) {
        sum = sum * 10 + *c;
    }
    sum
}

fn main() {
    let s = Shared { cores: Mutex::new(vec![]), want: 3 };
    println!("{}", shutdown(&s, Box::new(3)));
    println!("{}", shutdown(&s, Box::new(1)));
    println!("{}", shutdown(&s, Box::new(2)));
    let left: Vec<u32> = s.cores.lock().unwrap().drain(..).map(|b| *b).collect();
    println!("{:?}", left);
}
