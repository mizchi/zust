fn main() {
    let window = [isize::MAX - 3, 1, 8];
    println!("{}", window.into_iter().fold(0, isize::saturating_add) == isize::MAX);
    let add: fn(u128, u128) -> u128 = u128::saturating_add;
    println!("{}", add(u128::MAX - 1, 2) == u128::MAX);
}
