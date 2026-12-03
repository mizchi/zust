use std::env::VarError;
fn main() {
    let r: Result<String, u8> = Ok("abc".to_string());
    match r.as_deref() {
        Ok("abc") => println!("abc"),
        Ok(s) => println!("other {s}"),
        Err(e) => println!("err {e}"),
    }
    let e: Result<String, u8> = Err(3);
    println!("{:?}", e.as_deref());
    let mut m: Result<String, u8> = Ok("x".to_string());
    if let Ok(s) = m.as_deref_mut() { s.make_ascii_uppercase(); }
    println!("{:?}", m);
    let v: Result<Vec<u8>, ()> = Ok(vec![1, 2]);
    println!("{:?}", v.as_deref().map(|s| s.len()));
    let b: Result<Box<u8>, ()> = Ok(Box::new(4));
    println!("{:?}", b.as_deref());
    let missing: Result<String, VarError> = Err(VarError::NotPresent);
    match missing.as_deref() {
        Ok("1") => println!("one"),
        Ok(_) => println!("set"),
        Err(VarError::NotPresent) => println!("unset"),
        Err(_) => println!("bad"),
    }
}
