struct Text(String);
struct Ref(str);
impl std::ops::Deref for Text {
    type Target = Ref;
    fn deref(&self) -> &Ref {
        unsafe { &*(self.0.as_str() as *const str as *const Ref) }
    }
}
impl std::ops::Deref for Ref {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}
fn main() {
    let t = Text("hi".into());
    println!("{}", t.to_uppercase());
}
