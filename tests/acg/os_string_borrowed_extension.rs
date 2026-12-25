use std::ffi::{OsStr, OsString};
trait OsBytes {
    fn starts_with(&self, bytes: &[u8]) -> bool;
}
impl OsBytes for OsStr {
    fn starts_with(&self, bytes: &[u8]) -> bool {
        self.as_encoded_bytes().starts_with(bytes)
    }
}
fn takes(_: &OsStr) {}
fn direct(arg: OsString) -> bool {
    arg.starts_with(b"--")
}
fn from_it<I, T>(it: &mut std::iter::Peekable<I>) -> bool
where
    I: Iterator<Item = T>,
    T: Into<OsString> + Clone,
{
    while let Some(arg) = it.next() {
        let arg_os = arg.into();
        takes(&arg_os);
        if arg_os.starts_with(b"--") {
            return true;
        }
    }
    false
}
fn owned_ref(arg: &OsString) -> bool {
    arg.starts_with(b"--")
}
fn main() {
    let name = OsString::from("file");
    println!("{} {}", owned_ref(&name), name.starts_with(b"fi"));
    println!(
        "{} {} {}",
        direct(OsString::from("--input")),
        from_it(&mut vec!["--"].into_iter().peekable()),
        String::from("s").starts_with("s")
    );
}
