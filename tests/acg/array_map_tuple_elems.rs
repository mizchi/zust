// An array of tuples is the only array type here: `[(i32, u8); 2]` selects the prelude's array map too
fn main() {
    let a: [(i32, u8); 2] = [(1, 2), (3, 4)];
    let b = a.map(|x| x.0 + x.1 as i32);
    println!("{:?}", b);
}
