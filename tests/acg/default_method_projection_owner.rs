use std::mem::ManuallyDrop;
use std::ops::Deref;

struct Adapter(u32);

trait Short: Sized {
    type Anchor: Deref<Target = Self>;
    fn anchor(value: u32) -> Self::Anchor;

    fn try_anchor(value: u32) -> Result<Self::Anchor, ()> {
        Ok(Self::anchor(value))
    }
}

impl Short for Adapter {
    type Anchor = ManuallyDrop<Self>;

    fn anchor(value: u32) -> Self::Anchor {
        ManuallyDrop::new(Self(value))
    }
}

trait Long: Sized {
    type Anchor;
    fn anchor(value: u32) -> Self::Anchor;
}

impl Long for Adapter {
    type Anchor = Self;

    fn anchor(value: u32) -> Self::Anchor {
        Self(value)
    }
}

trait View {
    type Anchor;
    fn anchor(&self) -> Self::Anchor;

    fn try_anchor(&self) -> Result<Self::Anchor, ()> {
        Ok(self.anchor())
    }
}

impl View for Adapter {
    type Anchor = u32;

    fn anchor(&self) -> Self::Anchor {
        self.0
    }
}

fn view(value: &dyn View<Anchor = u32>) -> u32 {
    value.try_anchor().unwrap()
}

fn main() {
    let short: ManuallyDrop<Adapter> = <Adapter as Short>::try_anchor(41).unwrap();
    let long: Adapter = <Adapter as Long>::anchor(1);
    println!("{} {}", short.0 + long.0, view(&Adapter(42)));
}
