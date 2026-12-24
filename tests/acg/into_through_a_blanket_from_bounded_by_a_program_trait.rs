use std::marker::PhantomData;
use std::sync::Arc;

trait Number: Copy + std::fmt::Debug + Send + Sync + 'static {}
impl Number for i64 {}
impl Number for f64 {}

trait Measure<T>: Send + Sync + 'static {
    fn call(&self, m: T);
}
trait ComputeAggregation: Send + Sync + 'static {
    fn name(&self) -> &'static str;
}

struct AggregateFns<T> {
    measure: Arc<dyn Measure<T>>,
    collect: Arc<dyn ComputeAggregation>,
}

impl<A, T> From<A> for AggregateFns<T>
where
    A: Measure<T> + ComputeAggregation,
{
    fn from(value: A) -> Self {
        let inst: Arc<A> = Arc::new(value);
        Self { measure: inst.clone(), collect: inst }
    }
}

struct LastValue<T: Number> {
    limit: usize,
    _m: PhantomData<T>,
}
impl<T: Number> LastValue<T> {
    fn new(limit: usize) -> Self {
        LastValue { limit, _m: PhantomData }
    }
}
impl<T: Number> Measure<T> for LastValue<T> {
    fn call(&self, m: T) {
        println!("last {:?} {}", m, self.limit);
    }
}
impl<T: Number> ComputeAggregation for LastValue<T> {
    fn name(&self) -> &'static str {
        "last_value"
    }
}

struct AggregateBuilder<T> {
    limit: usize,
    _marker: PhantomData<T>,
}
impl<T: Number> AggregateBuilder<T> {
    fn last_value(&self) -> AggregateFns<T> {
        LastValue::new(self.limit).into()
    }
}

fn main() {
    let b: AggregateBuilder<i64> = AggregateBuilder { limit: 3, _marker: PhantomData };
    let f = b.last_value();
    f.measure.call(7);
    println!("{}", f.collect.name());
    let g: AggregateFns<f64> = LastValue::new(2).into();
    g.measure.call(1.5);
}
