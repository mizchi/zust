trait Type {
    const TAG: &'static u8;
}

trait ByNumber {
    const SINGLETON: &'static u8;
}

trait Numbers: ByNumber {}

trait ByName {
    const SINGLETON: &'static u32;
}

struct Marker;
impl Type for Marker {
    const TAG: &'static u8 = &7;
}

impl ByName for Marker {
    const SINGLETON: &'static u32 = &120;
}

impl ByNumber for Marker {
    const SINGLETON: &'static u8 = &8;
}

impl Numbers for Marker {}

struct Map<'a, T> {
    data: &'a u8,
    marker: core::marker::PhantomData<T>,
}

impl<T: Type> Map<'static, T> {
    const fn new() -> Self where T: ByNumber {
        Self { data: T::SINGLETON, marker: core::marker::PhantomData }
    }
}

fn name<T: ByName>() -> &'static u32 {
    T::SINGLETON
}

fn inherited<T: Numbers>() -> &'static u8 {
    T::SINGLETON
}

fn main() {
    println!("{} {} {} {}", Map::<Marker>::new().data, name::<Marker>(), Marker::TAG, inherited::<Marker>());
}
