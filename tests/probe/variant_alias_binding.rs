#![allow(non_camel_case_types, bindings_with_variant_name, unreachable_patterns)]
#[derive(Debug)]
enum Color { red, Green }

fn imported(c: Color) -> u8 {
    use Color::{red as selected};
    match c { selected => 1, _ => 2 }
}
fn bound(c: Color) -> u8 {
    match c { selected => match selected { Color::red => 3, Color::Green => 4 } }
}
#[deny(bindings_with_variant_name)]
mod generic {
    use super::Color;
    #[allow(bindings_with_variant_name)]
    pub(super) fn bound<T, U>(c: Color) -> u8 where T: Copy, U: Copy {
        match c {
            Green if { let ok; ok = true; ok } => {
                let result;
                result = match Green { Color::red => 1u8, Color::Green => 2 };
                result
            }
            _ => 0,
        }
    }
    macro_rules! define_allowed {
        () => { #[allow(bindings_with_variant_name)] pub(super) fn generated(c: Color) -> u8 { match c { Green => 7, _ => 0 } } };
    }
    define_allowed!();
}
fn inherited(c: Color) -> u8 {
    fn nested(c: Color) -> u8 { match c { Green => 7, _ => 0 } }
    nested(c)
}
mod records {
    enum E { A { x: u8 } }
    use self::E::A as selected;
    fn unrelated() { enum E { A } }
    pub fn parameter(selected: u8) -> u8 {
        let value = selected { x: selected };
        match value { selected { x: selected } => selected }
    }
    pub fn local() -> u8 {
        use self::E::A as named;
        let named = 5u8;
        let named { x } = named { x: named };
        x
    }
}
enum Light { Red, Yellow, Blue }
use Light::{Red /* selected variant */, Yellow as Yellow};
fn grouped(input: Light) -> u8 {
    match input { Red => 1, Yellow => 3, _ => 2 }
}
fn item_shadow() -> u8 {
    use Light::Red as choice;
    {
        const choice: Light = Light::Blue;
        match choice { Light::Blue => 9, _ => 0 }
    }
}
use Light::Red as red_light;
fn owner_shadow() -> u8 {
    struct Light;
    impl Light { const Red: crate::Light = crate::Light::Blue; }
    match red_light { crate::Light::Red => 7, _ => 0 }
}
mod traffic { pub enum Signal { Red = 8 } }
fn imported_owner() -> u8 {
    use Light::Red as choice;
    use traffic::Signal as Light;
    choice as u8
}
fn local_owner() -> u8 {
    enum E { A = 1 }
    use E::A as selected;
    { enum E { A = 3 } selected as u8 }
}
mod callable {
    enum E<T> { A { x: T } }
    use self::E::A as selected;
    fn selected<T>() -> u8 { 7 }
    pub fn check() -> u8 {
        let f = selected::<Option<u8>>;
        let selected { x } = selected::<u8> { x: 1 };
        f() + selected::<u8>() + x
    }
}
fn generic_field() -> u8 {
    enum Choice { Hit = 4 }
    use Choice::Hit as selected;
    struct Record<T> { selected: T }
    let record = Record::<Choice> { selected };
    record.selected as u8
}
mod impl_generics {
    enum Choice { Selected = 5 }
    use Choice::Selected as selected;
    struct Wrap<T>(T);
    trait Output { type Item; }
    impl<selected> Output for Wrap<selected> {
        type Item = Option<selected>;
    }
    impl<selected> Wrap<selected> {
        fn value(self, other: Option<selected>) -> Option<selected> {
            let pair: (Option<selected>, i32) = (other, selected as i32);
            assert_eq!(pair.1, 5);
            pair.0
        }
    }
    pub fn check() -> i32 {
        let value: <Wrap<i32> as Output>::Item = Wrap(11).value(Some(13));
        value.unwrap()
    }
}

fn main() {
    println!("{}", impl_generics::check());
    println!("{}", generic_field());
    println!("{}", callable::check());
    println!("{}", local_owner());
    println!("{}", imported_owner());
    println!("{}", owner_shadow());
    println!("{}", item_shadow());
    println!("{} {}", grouped(Light::Blue), grouped(Light::Yellow));
    println!("{} {}", records::parameter(3), records::local());
    println!("{}", inherited(Color::red));
    println!("{}", generic::bound::<u8, u16>(Color::Green));
    println!("{}", generic::generated(Color::red));
    use Color::red as selected;
    println!("{} {} {}", imported(Color::Green), bound(Color::red), stringify!(selected));
    match Color::red { Green => println!("{:?}", Green), _ => {} }
    println!("{}", matches!(Color::Green, selected));
}
