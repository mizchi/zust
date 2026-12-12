#[derive(Clone, Copy)]
struct Second<const N: u128 = 1>;
#[derive(Clone, Copy)]
struct Day<const N: u128 = 1>;
#[derive(Clone, Copy)]
struct Minute;

trait MultipleOf<Unit, Output> {
    const VALUE: Output;
}

impl MultipleOf<Second, i64> for Day {
    const VALUE: i64 = 86_400;
}

impl MultipleOf<Minute, i64> for Day {
    const VALUE: i64 = 1440;
}

const fn multiple_of_value<Unit, Output, Larger>(_: Larger) -> Output
where
    Larger: MultipleOf<Unit, Output> + Copy,
{
    Larger::VALUE
}

impl Second<1> {
    const fn per_t<Output>(larger: impl MultipleOf<Self, Output> + Copy) -> Output {
        multiple_of_value(larger)
    }
}

fn main() {
    assert_eq!(Second::per_t::<i64>(Day::<1>), 86_400);
}
