// `[T]::rsplitn(n, pred)`: at most n pieces from the back, the last one the rest (typed-path's rsplit_file_at_dot)
fn rsplit_file_at_dot(file: &[u8]) -> (Option<&[u8]>, Option<&[u8]>) {
    if file == b".." {
        return (Some(file), None);
    }
    let mut iter = file.rsplitn(2, |b| *b == b'.');
    let after = iter.next();
    let before = iter.next();
    if before == Some(b"") { (Some(file), None) } else { (before, after) }
}

fn show(p: (Option<&[u8]>, Option<&[u8]>)) -> String {
    let s = |x: Option<&[u8]>| x.map(|b| String::from_utf8_lossy(b).into_owned());
    format!("{:?} {:?}", s(p.0), s(p.1))
}

fn main() {
    for f in [&b"archive.tar.gz"[..], b"README", b".bashrc", b"..", b"a.", b""] {
        println!("{}", show(rsplit_file_at_dot(f)));
    }
    let v = [1, 0, 2, 3, 0, 4, 0, 5];
    for n in 0..5 {
        let parts: Vec<&[i32]> = v.rsplitn(n, |x| *x == 0).collect();
        println!("{n}: {:?}", parts);
    }
    let words: Vec<Vec<char>> = "a-b-c".chars().collect::<Vec<_>>().rsplitn(2, |c| *c == '-').map(|w| w.to_vec()).collect();
    println!("{:?}", words);
}
