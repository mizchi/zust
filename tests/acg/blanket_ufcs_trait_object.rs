mod measure {
    pub trait Width {
        fn width(&self) -> usize;
        fn width_mut(&mut self) -> usize;
        fn boxed(self: Box<Self>) -> usize;
    }
    impl<T> Width for T {
        fn width(&self) -> usize {
            std::mem::size_of::<T>()
        }
        fn width_mut(&mut self) -> usize {
            std::mem::size_of::<T>()
        }
        fn boxed(self: Box<Self>) -> usize {
            std::mem::size_of::<T>()
        }
    }
}
trait Child: measure::Width {}
impl Child for u16 {}
fn via(d: &dyn measure::Width) -> usize {
    measure::Width::width(d)
}
fn nested(d: &dyn measure::Width) -> bool {
    measure::Width::width(&d) == std::mem::size_of::<&dyn measure::Width>()
}
fn mutate(d: &mut dyn measure::Width) -> usize {
    measure::Width::width_mut(d)
}
fn boxed(d: Box<dyn measure::Width>) -> usize {
    measure::Width::boxed(d)
}
fn super_width(d: &dyn Child) -> usize {
    measure::Width::width(d)
}
fn main() {
    println!(
        "{} {} {} {} {} {}",
        via(&1u8),
        via(&1u64),
        nested(&1u8),
        mutate(&mut 7u32),
        super_width(&7u16),
        boxed(Box::new(8u64))
    );
}
