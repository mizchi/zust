fn split_drive(component: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = component;
    while let [drive, b':', ..] = rest.as_bytes()
        && drive.is_ascii_alphabetic()
    {
        out.push(rest[..2].to_string());
        rest = &rest[2..];
    }
    out.push(rest.to_string());
    out
}

fn main() {
    println!("{:?}", split_drive("c:d:x"));
    println!("{:?}", split_drive("1:x"));
    let mut v = vec![3, 0, 5, 7];
    let mut n = 0;
    'outer: while let Some(x) = v.pop()
        && x != 0
    {
        n += x;
        if n > 100 {
            break 'outer;
        }
        if x == 5 {
            continue;
        }
    }
    println!("{n} {:?}", v);
}
