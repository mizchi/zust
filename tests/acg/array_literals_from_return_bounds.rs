trait FromLanes<A> {
    fn from_lanes(lanes: A) -> Self;
}
struct Lane([u32; 4]);
impl FromLanes<[u32; 4]> for Lane {
    fn from_lanes(lanes: [u32; 4]) -> Self { Self(lanes) }
}
fn vector<V, A>(lanes: A) -> V where V: FromLanes<A> {
    V::from_lanes(lanes)
}
fn main() {
    let first: Lane = vector([1, 2, 3, 4]);
    let repeated: Lane = vector([7; 4]);
    let explicit = vector::<Lane, _>([8, 9, 10, 11]);
    println!("{} {} {}", first.0[0], repeated.0[2], explicit.0[3]);
}
