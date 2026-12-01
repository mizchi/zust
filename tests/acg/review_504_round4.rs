// #504 review, round 4: `.into()` a `Box < [T] >` / `Box < str >` written with spaces
fn main() {
    let b: Box < [u8] > = vec![1u8, 2].into();
    let s: Box < str > = String::from("hi").into();
    println!("{:?} {}", b, s);
}
