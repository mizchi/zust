use std::borrow::Borrow;

struct View(u32);
struct Owned(View);

impl Clone for Owned {
    fn clone(&self) -> Self {
        Self(View((self.0).0 + 1))
    }
}

impl Borrow<View> for Owned {
    fn borrow(&self) -> &View {
        &self.0
    }
}

impl ToOwned for View {
    type Owned = Owned;

    fn to_owned(&self) -> Owned {
        Owned(View(self.0 + 2))
    }
}

fn main() {
    let value = Owned(View(10));
    let cloned = (&value).to_owned();
    let converted = View(10).to_owned();
    let text: String = "hi".to_owned();
    let number: u8 = 12u8.to_owned();
    println!("{} {} {} {}", (cloned.0).0, (converted.0).0, text, number);
}
