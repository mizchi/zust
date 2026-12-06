struct Input(u32);
struct Narrow(u32);
struct Wide(u32);
struct Output(u32);

trait Restore<Store> {
    fn restore(value: Store) -> Self;
}

impl Restore<Narrow> for Output {
    fn restore(value: Narrow) -> Self {
        Self(value.0 + 100)
    }
}

impl Restore<Wide> for Output {
    fn restore(value: Wide) -> Self {
        Self(value.0 + 200)
    }
}

impl From<Input> for Wide {
    fn from(value: Input) -> Self {
        Self(value.0)
    }
}

fn restore<Store, Value: Restore<Store>>(value: Store) -> Value {
    Value::restore(value)
}

trait Family {
    type Value: Restore<Wide>;
}

struct Test;
impl Family for Test {
    type Value = Output;
}

fn assemble<F: Family>(_: F, value: Input) -> F::Value {
    restore(value.into())
}

fn main() {
    println!(
        "{} {}",
        assemble(Test, Input(3)).0,
        assemble(Test, Input(5)).0
    );
}
