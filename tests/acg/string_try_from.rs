use std::ffi::CString;

fn convert<S, X: TryFrom<S>>() -> &'static str { "TryFrom" }

fn main() {
    println!("{}", convert::<Vec<u8>, String>());
    println!("{}", convert::<CString, String>());
    let ok = String::try_from(vec![104u8, 105]);
    println!("{:?}", ok);
    let bad = String::try_from(vec![0xffu8, 0x61]);
    println!("{:?}", bad.map_err(|e| e.into_bytes()));
    let s: Result<String, _> = CString::new("tea").unwrap().try_into();
    println!("{:?}", s);
    let t: String = vec![b'o', b'k'].try_into().unwrap();
    println!("{}", t);
}
