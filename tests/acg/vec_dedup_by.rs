// `Vec::dedup_by(|a, b| ..)`: a is the element, b the last one kept, which the closure may change (regex-syntax's
// literal sequences)
fn main() {
    let mut v = vec!["a".to_string(), "A".to_string(), "b".to_string(), "B".to_string(), "b".to_string(), "c".to_string()];
    v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    println!("{:?}", v);
    let mut w = vec![(1, 0), (1, 5), (2, 1), (2, 2), (3, 0)];
    w.dedup_by(|a, b| {
        if a.0 != b.0 {
            return false;
        }
        b.1 += a.1;
        true
    });
    println!("{:?}", w);
}
