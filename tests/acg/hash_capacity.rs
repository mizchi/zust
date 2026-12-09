// `HashMap::capacity` / `HashSet::capacity`: what they hold before they grow (tracing-subscriber's extensions).
// The numbers are the table's own, so only what std promises is printed
use std::collections::{HashMap, HashSet};

fn main() {
    let empty: HashMap<u32, u32> = HashMap::new();
    println!("empty {}", empty.capacity() == 0);
    let mut m: HashMap<u32, String> = HashMap::with_capacity(10);
    let before = m.capacity();
    println!("with_capacity {}", before >= 10);
    for i in 0..10 {
        m.insert(i, i.to_string());
    }
    println!("no growth {}", m.capacity() == before);
    for i in 10..100 {
        m.insert(i, i.to_string());
    }
    println!("grown {} {}", m.capacity() >= m.len(), m.len());
    let grown = m.capacity();
    m.clear();
    println!("clear keeps {}", m.capacity() == grown);
    let mut s: HashSet<&str> = HashSet::with_capacity(3);
    s.insert("a");
    println!("set {} {}", s.capacity() >= 3, s.len());
}
