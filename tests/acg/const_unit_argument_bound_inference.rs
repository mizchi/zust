#[derive(Clone, Copy)]
struct Tick<const N: u128 = 1>;

#[derive(Clone, Copy)]
struct Window<const N: u128 = 1>;

struct Other;

trait MultipleOf<Unit, Output> {
    const VALUE: Output;
}

impl MultipleOf<Tick, i64> for Window<2> {
    const VALUE: i64 = 42;
}

impl MultipleOf<Other, i64> for Window<3> {
    const VALUE: i64 = 33;
}

impl MultipleOf<Tick, u16> for Window<4> {
    const VALUE: u16 = 16;
}

const fn multiple_of_value<Unit, Output, Larger>(_: Larger) -> Output
where
    Larger: MultipleOf<Unit, Output> + Copy,
{
    Larger::VALUE
}

impl Tick<1> {
    const fn scale<Output>(larger: impl MultipleOf<Self, Output> + Copy) -> Output {
        multiple_of_value(larger)
    }
}

fn free_scale<Output, Larger: MultipleOf<Tick, Output> + Copy>(larger: Larger) -> Output {
    multiple_of_value(larger)
}

fn main() {
    assert_eq!(Tick::scale::<i64>(Window), 42);
    let contextual: u16 = Tick::scale(Window);
    assert_eq!(contextual, 16);
    assert_eq!(free_scale::<i64, _>(Window), 42);
}
