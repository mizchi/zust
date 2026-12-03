// An array's `map` where the source writes no `[T; N]`: an array literal (`let a = [1u8, 2]`), an array type over
// several lines, and a map of a `[..]` literal itself (#679's review)
fn main() {
    let a = [1u8, 2];
    let b = a.map(|x| x);
    let c = b.map(|x| x as u32 * 300);
    println!("{:?} {:?} {}", b, c, c.len());
    let d = [String::from("a"), String::from("bc")];
    let e = d.map(|s| s.len());
    println!("{:?} {:?}", e, [3i64, -4].map(i64::abs));
    let t: [
        (i32, u8); 2
    ] = [(1, 2), (3, 4)];
    println!("{:?}", t.map(|p| p.0 + p.1 as i32));
    let v: Vec<i32> = vec![1, 2, 3];
    println!("{:?}", v.iter().map(|x| x * 2).collect::<Vec<_>>());
}
