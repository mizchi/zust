const BELOW: i128 = -1;

struct Number<const N: usize>;
type Alias<const N: usize> = Number<N>;

fn consume(_: Alias<{ BELOW }>) {}

fn main() {}
