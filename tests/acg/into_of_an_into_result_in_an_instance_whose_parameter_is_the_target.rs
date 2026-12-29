// In a generic fn's instance whose parameter is its bound's target (`P: Into<Probability>` with P = Probability),
// the parameter's value converts by the bound, and the result's own `into` is Probability's, to the f64 its use
// takes (proptest's `option::weighted`, `let prob = probability_of_some.into().into();`)
#[derive(Clone, Copy, Debug)]
pub struct Probability(f64);
impl From<f64> for Probability {
    fn from(x: f64) -> Self {
        Probability(x)
    }
}
impl From<Probability> for f64 {
    fn from(p: Probability) -> f64 {
        p.0
    }
}
fn float_to_weight(x: f64) -> (u32, u32) {
    ((x * 10.0) as u32, 1)
}
pub fn weighted(probability_of_some: impl Into<Probability>) -> u32 {
    let prob = probability_of_some.into().into();
    let (a, b) = float_to_weight(prob);
    a + b
}
pub fn halved<P: Into<Probability>>(p: P) -> f64 {
    let q = (p.into()).into();
    float_to_weight(q).0 as f64 / 2.0
}
fn main() {
    println!("{} {} {} {}", weighted(0.5), weighted(Probability(0.25)), halved(Probability(0.8)), halved(0.4));
}
