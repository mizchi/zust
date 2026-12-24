#[derive(Default, Debug)]
pub struct M {
    pub name: Option<String>,
    pub items: Option<Vec<u8>>,
}
fn push(s: &mut String) {
    s.push('x');
}
fn main() {
    let mut m = M::default();
    push(m.name.get_or_insert_with(::core::default::Default::default));
    push(m.name.get_or_insert_with(Default::default));
    m.items.get_or_insert_with(::core::default::Default::default).push(3);
    let v: Vec<u8> = m.items.take().map_or_else(Default::default, |v| v);
    println!("{:?} {:?}", m, v);
}
