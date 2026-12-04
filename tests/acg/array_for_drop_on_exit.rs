struct Trace(u32);
impl Drop for Trace {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn returns_early() -> u32 {
    for trace in [Trace(1), Trace(2), Trace(3)] {
        if trace.0 == 2 {
            return trace.0;
        }
    }
    0
}

fn main() {
    println!("returned {}", returns_early());

    'outer: for n in 0..2 {
        for trace in [Trace(11 + n * 10), Trace(12 + n * 10)] {
            println!("visited {}", trace.0);
            continue 'outer;
        }
    }

    for _ in [Trace(31), Trace(32)] {
        println!("wildcard body");
        break;
    }
    println!("wildcard done");
}
