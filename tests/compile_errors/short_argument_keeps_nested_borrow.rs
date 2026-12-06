struct Holder<'a>(Option<&'a u8>);
struct Property<'a>(&'a u8);

impl<'a> Holder<'a> {
    fn set<'short>(&mut self, property: &'short mut Property<'a>) {
        self.0 = Some(property.0);
    }
}

fn main() {
    let mut value = 1u8;
    let mut property = Property(&value);
    let mut holder = Holder(None);
    holder.set(&mut property);
    value = 2;
    println!("{} {}", holder.0.unwrap(), value);
}
