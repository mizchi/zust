trait Diag {
    fn text(&self) -> &str;
}
struct Message(String);
impl Diag for Message {
    fn text(&self) -> &str {
        &self.0
    }
}
impl From<&str> for Box<dyn Diag> {
    fn from(s: &str) -> Self {
        From::from(String::from(s))
    }
}
impl From<&str> for Box<dyn Diag + Send + Sync + '_> {
    fn from(s: &str) -> Self {
        From::from(String::from(s))
    }
}
impl From<String> for Box<dyn Diag> {
    fn from(s: String) -> Self {
        let e: Box<dyn Diag + Send + Sync> = From::from(s);
        e
    }
}
impl From<String> for Box<dyn Diag + Send + Sync> {
    fn from(s: String) -> Self {
        Box::new(Message(s))
    }
}
fn main() {
    let d: Box<dyn Diag> = From::from("ok");
    println!("{}", d.text());
}
