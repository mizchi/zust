// `v.split(pred)` / `splitn` / `rsplit` / `split_inclusive` of a Vec: the items are `&[T]`, with a slice's methods
// (whoami's `machine_info.split(|b| *b == b'\n')` of an `fs::read` Vec, each line's `strip_prefix(..)`)
fn pretty(machine_info: Vec<u8>) -> Result<Option<String>, String> {
    for i in machine_info.split(|b| *b == b'\n') {
        let mut j = i.split(|b| *b == b'=');
        if j.next() == Some(b"PRETTY_HOSTNAME") {
            let p = j.next().ok_or(String::from("parsing failed"))?;
            let p = p.strip_prefix(b"\"").unwrap_or(p).strip_suffix(b"\"").unwrap_or(p);
            return Ok(Some(String::from_utf8_lossy(p).into_owned()));
        }
    }
    Ok(None)
}

fn main() {
    println!("{:?}", pretty(b"A=1\nPRETTY_HOSTNAME=\"box\"\n".to_vec()));
    println!("{:?} {:?}", pretty(b"PRETTY_HOSTNAME".to_vec()), pretty(Vec::new()));
    let data: Vec<u8> = b"NAME=zust\nID=z\n\nVERSION=1".to_vec();
    for line in data.split(|b| *b == b'\n') {
        let rest = line.strip_prefix(b"ID=").unwrap_or(line);
        println!("{:?} {:?} {}", line.len(), String::from_utf8_lossy(rest), line.is_empty());
    }
    let mut parts = data.splitn(2, |b| *b == b'=');
    let key = parts.next().unwrap();
    println!("{:?} {:?}", String::from_utf8_lossy(key), parts.next().map(|p| p.len()));
    let last = data.rsplit(|b| *b == b'\n').next().unwrap();
    println!("{:?}", last.strip_suffix(b"=1").map(|s| String::from_utf8_lossy(s).into_owned()));
    let back: Vec<usize> = data.rsplitn(3, |b| *b == b'\n').map(|s| s.len()).collect();
    println!("{:?}", back);
    let nums = vec![1, 2, 0, 3, 0, 0, 4];
    let incl: Vec<&[i32]> = nums.split_inclusive(|x| *x == 0).collect();
    println!("{:?} {}", incl, incl.iter().map(|s| s.iter().sum::<i32>()).max().unwrap());
    let mut m = vec![5, 1, 6, 1, 7];
    for chunk in m.split_mut(|x| *x == 1) {
        chunk.reverse();
        if let Some(f) = chunk.first_mut() { *f *= 10; }
    }
    println!("{:?}", m);
}
