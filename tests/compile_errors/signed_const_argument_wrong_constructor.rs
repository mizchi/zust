const BELOW: i128 = -1;

struct Number<const N: usize>;

fn main() {
    let _ = Number::<{ BELOW }>;
}
