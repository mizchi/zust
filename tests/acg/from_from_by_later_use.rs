// #316: From::from whose impl the result chooses, the result known only from a later use (`let r = From::from(v);
// Ok(r)`, untrusted's read_bytes `.map(From::from).ok_or(())?`); ToString::to_string and u64::from as values
struct Input<'a>(&'a [u8]);

impl<'a> From<&'a [u8]> for Input<'a> {
    fn from(b: &'a [u8]) -> Self {
        Input(b)
    }
}

// untrusted 0.9's Reader::read_bytes: the impl is chosen by the result, which only `Ok(ret)` says
fn read_bytes(v: &[u8], n: usize) -> Result<Input<'_>, ()> {
    let ret = v.get(0..n).map(From::from).ok_or(())?;
    Ok(ret)
}

fn main() {
    println!("{}", read_bytes(&[1, 2, 3], 2).unwrap().0.len());
    let v = [1u8, 2, 3];
    let s: Vec<String> = v.iter().map(ToString::to_string).collect();
    let w: Vec<u64> = v.iter().copied().map(u64::from).collect();
    println!("{s:?} {w:?}");
    println!("{} {} {}", b2(&[1, 2, 3]).unwrap().0.len(), c(&[1]).unwrap().0.len(), d(&[1, 2, 3]).unwrap().0.len());
}
fn b2(v: &[u8]) -> Result<Input<'_>, ()> { let r = v.get(0..2).map(|x| From::from(x)).ok_or(())?; Ok(r) }
fn c(v: &[u8]) -> Result<Input<'_>, ()> { let r = From::from(v); Ok(r) }
fn d(v: &[u8]) -> Option<Input<'_>> { let r = v.get(0..2).map(|x| From::from(x)); r }
