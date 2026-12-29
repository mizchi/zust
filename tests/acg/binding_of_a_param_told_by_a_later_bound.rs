// A where clause's binding on a parameter that only a later bound tells: `A: Arbitrary<Parameters = P>` is read
// before `S: Strategy<Value = A>` gives A from the expected result, and P is still A's Parameters, which types the
// argument's `Default::default()` (proptest's arbitrary_with with product_pack! arguments)
use std::fmt;

trait Strategy: fmt::Debug {
    type Value: fmt::Debug;
    fn pick(&self) -> Self::Value;
}

trait Arbitrary: Sized + fmt::Debug {
    type Parameters: Default;
    type Strategy: Strategy<Value = Self>;
    fn arbitrary_with(args: Self::Parameters) -> Self::Strategy;
}

type StrategyFor<A> = <A as Arbitrary>::Strategy;

#[derive(Debug, Clone, Copy)]
struct Probability(f64);

impl Default for Probability {
    fn default() -> Self {
        Probability(0.5)
    }
}

#[derive(Debug, Clone)]
struct Just<T>(T);

impl<T: fmt::Debug + Clone> Strategy for Just<T> {
    type Value = T;
    fn pick(&self) -> T {
        self.0.clone()
    }
}

#[derive(Debug)]
struct OptionStrategy<S>(Probability, S);

impl<S: Strategy> Strategy for OptionStrategy<S> {
    type Value = Option<S::Value>;
    fn pick(&self) -> Option<S::Value> {
        if (self.0).0 > 0.6 { Some(self.1.pick()) } else { None }
    }
}

impl Arbitrary for usize {
    type Parameters = ();
    type Strategy = Just<usize>;
    fn arbitrary_with(_: ()) -> Just<usize> {
        Just(7)
    }
}

#[derive(Debug, Default)]
struct StringParam(u8);

impl Arbitrary for String {
    type Parameters = StringParam;
    type Strategy = Just<String>;
    fn arbitrary_with(p: StringParam) -> Just<String> {
        Just(format!("s{}", p.0))
    }
}

impl<A: Arbitrary> Arbitrary for Option<A> {
    type Parameters = (Probability, A::Parameters);
    type Strategy = OptionStrategy<A::Strategy>;
    fn arbitrary_with(args: Self::Parameters) -> Self::Strategy {
        OptionStrategy(args.0, A::arbitrary_with(args.1))
    }
}

impl<A: Strategy, B: Strategy> Strategy for (A, B) {
    type Value = (A::Value, B::Value);
    fn pick(&self) -> Self::Value {
        (self.0.pick(), self.1.pick())
    }
}

impl<A: Arbitrary, B: Arbitrary> Arbitrary for (A, B) {
    type Parameters = (A::Parameters, B::Parameters);
    type Strategy = (A::Strategy, B::Strategy);
    fn arbitrary_with(args: Self::Parameters) -> Self::Strategy {
        (A::arbitrary_with(args.0), B::arbitrary_with(args.1))
    }
}

fn arbitrary_with<A, S, P>(args: P) -> S
where
    P: Default,
    S: Strategy<Value = A>,
    A: Arbitrary<Strategy = S, Parameters = P>,
{
    A::arbitrary_with(args)
}

#[derive(Debug)]
struct Map<S, F> {
    source: S,
    fun: F,
}

impl<S: Strategy, O: fmt::Debug> Strategy for Map<S, fn(S::Value) -> O> {
    type Value = O;
    fn pick(&self) -> O {
        (self.fun)(self.source.pick())
    }
}

fn static_map<S: Strategy, O: fmt::Debug>(source: S, fun: fn(S::Value) -> O) -> Map<S, fn(S::Value) -> O> {
    Map { source, fun }
}

type Mapped<I, O> = Map<StrategyFor<I>, fn(I) -> O>;

#[derive(Debug)]
struct Builder(usize, String);

fn builder(probability: f64) -> Mapped<(Option<usize>, Option<String>), Builder> {
    let prob = Probability(probability);
    let args = ((prob, Default::default()), (prob, Default::default()));
    static_map(arbitrary_with(args), |(size, name)| Builder(size.unwrap_or(1), name.unwrap_or_default()))
}

fn main() {
    let unit: Just<usize> = arbitrary_with(Default::default());
    let string: Just<String> = arbitrary_with(StringParam(4));
    println!("{:?} {:?}", unit.pick(), string.pick());
    let option: StrategyFor<Option<usize>> = arbitrary_with((Probability(0.9), Default::default()));
    println!("{:?}", option.pick());
    println!("{:?} {:?}", builder(0.7).pick(), builder(0.2).pick());
}
