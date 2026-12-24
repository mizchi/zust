trait MapAccess<'de> {
    fn next(&mut self) -> Option<&'de str>;
}
trait Visitor<'de>: Sized {
    type Value;
    fn visit_map<A: MapAccess<'de>>(self, a: A) -> Result<Self::Value, String>;
}
struct De<'de> {
    input: &'de str,
}
struct Items<'a, 'de> {
    de: &'a mut De<'de>,
}
impl<'a, 'de> MapAccess<'de> for Items<'a, 'de> {
    fn next(&mut self) -> Option<&'de str> {
        if self.de.input.is_empty() {
            return None;
        }
        let (a, b) = self.de.input.split_at(1);
        self.de.input = b;
        Some(a)
    }
}
impl<'de> De<'de> {
    fn eat(&mut self) {
        self.input = "";
    }
    fn any<V: Visitor<'de>>(&mut self, visitor: V) -> Result<V::Value, String> {
        let v = visitor.visit_map(Items { de: &mut *self })?;
        self.eat();
        Ok(v)
    }
}
struct First;
impl<'de> Visitor<'de> for First {
    type Value = &'de str;
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<&'de str, String> {
        a.next().ok_or("none".to_string())
    }
}
fn main() {
    let mut de = De { input: "xy" };
    println!("{:?}", de.any(First));
}
