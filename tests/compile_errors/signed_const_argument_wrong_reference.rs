const BELOW: &i128 = &-1;

fn take<const N: usize>() {}

fn main() {
    take::<{ BELOW }>();
}
