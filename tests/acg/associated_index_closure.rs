use std::ops::Index;
struct Id(usize);
trait Key {
    type Data;
    fn get(self, table: &Table) -> &Self::Data;
}
impl Key for Id {
    type Data = u32;
    fn get(self, table: &Table) -> &u32 {
        &table.0[self.0]
    }
}
struct Table([u32; 2]);
impl<T: Key> Index<T> for Table {
    type Output = T::Data;
    fn index(&self, key: T) -> &Self::Output {
        key.get(self)
    }
}
struct Group<T>(T);
impl<T> Group<T> {
    fn map<U>(x: Self, f: impl FnOnce(T) -> U) -> Group<U> {
        Group(f(x.0))
    }
}
impl Table {
    fn read(&self, a: Id) {
        let a = Group(a);
        let a = Group::map(a, |id| &self[id]);
        println!("{:?}", a.0);
    }
}
fn main() {
    let t = Table([42, 7]);
    t.read(Id(1));
    t.read(Id(0));
}
