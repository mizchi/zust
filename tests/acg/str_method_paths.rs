// `str`'s methods by the primitive's path: as values (`.map(str::to_string)`, autocfg) and called
// (`str::len(s)`)
fn main() {
    more();
    calls();
    module_fns();
    println!("{:?}", flags(String::from(" -a  -b ")));
    let a = "a,b";
    let v: Vec<String> = a.split(',').map(str::to_owned).collect();
    let w: Vec<usize> = a.split(',').map(str::len).collect();
    let x: Vec<String> = a.split(',').map(ToString::to_string).collect();
    let z: Vec<String> = a.split(',').map(str::to_uppercase).collect();
    println!("{:?} {:?} {:?} {:?}", v, w, x, z);
}
fn more() {
    let a = " x ,y";
    let t: Vec<&str> = a.split(',').map(str::trim).collect();
    let n: Vec<bool> = a.split(',').map(str::is_empty).collect();
    let b: Vec<&[u8]> = a.split(',').map(str::as_bytes).collect();
    println!("{:?} {:?} {:?}", t, n, b);
}

fn calls() {
    let a = "Ab c";
    let v: Vec<String> = a.split(' ').map(|x| str::to_string(x)).collect();
    let w: Vec<usize> = a.split(' ').map(|x| str::len(x)).collect();
    let o: Vec<String> = a.split(' ').map(|x| str::to_owned(x)).collect();
    let u: Vec<String> = a.split(' ').map(|x| str::to_uppercase(x)).collect();
    let t: Vec<&str> = a.split(' ').map(|x| str::trim(x)).collect();
    let e: Vec<bool> = a.split(' ').map(|x| str::is_empty(x)).collect();
    println!("{:?} {:?} {:?} {:?} {:?} {:?}", v, w, o, u, t, e);
    let padded = String::from(" borrowed ");
    assert_eq!(str::trim(&padded), "borrowed");
    let boxed = String::from("owned").into_boxed_str();
    assert_eq!(str::into_string(boxed), "owned");
}

// (`core::str`'s functions by the same path: not methods of `str`)
fn module_fns() {
    let b: &[u8] = b"ok";
    let s = unsafe { str::from_utf8_unchecked(b) };
    println!("{} {:?}", s, str::from_utf8(&b[..1]));
    let mut bytes = *b"ok";
    let text = unsafe { str::from_utf8_unchecked_mut(&mut bytes) };
    text.make_ascii_uppercase();
    assert_eq!(bytes, *b"OK");
}

// (a chain whose closures' types come from the method values: autocfg's RUSTFLAGS)
fn flags(r: String) -> Vec<String> {
    r.split(' ').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}
