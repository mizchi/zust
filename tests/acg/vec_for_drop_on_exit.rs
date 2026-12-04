struct Trace(u32);
impl Drop for Trace {
    fn drop(&mut self) { println!("drop {}", self.0); }
}

fn returns_early() -> u32 {
    for trace in vec![Trace(11), Trace(12), Trace(13)] {
        if trace.0 == 12 { return trace.0; }
    }
    0
}

fn main() {
    let values = vec![Trace(1), Trace(2), Trace(3)];
    for trace in values {
        if trace.0 == 2 { break; }
    }
    println!("value exit {}", returns_early());

    let reversed = vec![Trace(21), Trace(22), Trace(23)];
    'stop: for (index, trace) in reversed.into_iter().rev().enumerate() {
        println!("reversed {} {}", index, trace.0);
        for _ in 0..1 { break 'stop; }
    }
    println!("reversed exit");
}
