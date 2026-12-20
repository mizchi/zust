fn convert(curves: Result<Vec<u32>, ()>) -> Result<u32, ()> {
    let [a, b, c] = curves?.try_into().map_err(|_| ())?;
    Ok(a + b + c)
}
fn main() {
    println!("{:?}", convert(Ok(vec![1, 2, 3])));
}
