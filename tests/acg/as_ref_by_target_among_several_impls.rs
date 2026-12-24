// A type with an AsRef impl for each of several targets, `as_ref()` on it in generic bodies: the impl of the
// target the bound or the expected type asks for, not the first one declared
#[repr(transparent)]
pub struct Name { inner: str }
impl Name {
    pub fn new<S: AsRef<str> + ?Sized>(s: &S) -> &Self {
        unsafe { &*(s.as_ref() as *const str as *const Self) }
    }
    pub fn as_str(&self) -> &str { &self.inner }
}
impl AsRef<[u8]> for Name {
    fn as_ref(&self) -> &[u8] { self.inner.as_bytes() }
}
impl AsRef<str> for Name {
    fn as_ref(&self) -> &str { &self.inner }
}
impl AsRef<Name> for Name {
    fn as_ref(&self) -> &Name { self }
}
impl AsRef<Name> for str {
    fn as_ref(&self) -> &Name { Name::new(self) }
}
struct Joined { inner: String }
impl Joined {
    fn push<P: AsRef<Name>>(&mut self, part: P) {
        self.inner.push('/');
        self.inner.push_str(part.as_ref().as_str());
    }
}
fn text_len(s: impl AsRef<str>) -> usize {
    let t: &str = s.as_ref();
    t.chars().count()
}
fn byte_sum<B: AsRef<[u8]>>(b: B) -> u32 {
    b.as_ref().iter().map(|&x| x as u32).sum()
}
fn main() {
    let n = Name::new("ab");
    let m = Name::new(n);
    let mut j = Joined { inner: String::from("x") };
    j.push(n);
    j.push("cd");
    println!("{} {} {}", m.as_str(), j.inner, text_len(n));
    println!("{} {}", byte_sum(n), byte_sum("ab"));
}
