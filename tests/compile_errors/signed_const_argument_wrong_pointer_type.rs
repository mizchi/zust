const BELOW: isize = -1;

fn take<const N: i64>() {}

fn main() {
    take::<{ BELOW }>();
}
