const BELOW: i128 = -1;

struct Number<const N: usize = { BELOW }>;

fn inspect(_: Number) {}

fn main() {}
