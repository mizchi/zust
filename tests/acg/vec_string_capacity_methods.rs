// #256: Vec's shrink_to_fit / shrink_to / set_len, String's reserve / reserve_exact / shrink_to_fit (aho-corasick,
// regex-automata, semver, regex-syntax)
fn main() {
    let mut v: Vec<u32> = Vec::with_capacity(10);
    v.push(1); v.push(2);
    v.shrink_to_fit();
    v.shrink_to(1);
    let mut w: Vec<u8> = Vec::with_capacity(4);
    unsafe { w.as_mut_ptr().write(7); w.set_len(1); }
    let mut s = String::new();
    s.reserve(16);
    s.reserve_exact(4);
    s.push_str("ab");
    s.shrink_to_fit();
    println!("{:?} {:?} {} {}", v, w, s, s.capacity() >= 2);
}
