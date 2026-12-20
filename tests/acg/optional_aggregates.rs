fn main() {
    let o: Option<i32> = [Some(1), Some(2)].into_iter().sum();
    let r: Result<i32, String> = vec![Ok(1), Ok(2)].into_iter().sum();
    let p: Option<u64> = [Some(2u64), Some(3)].into_iter().product();
    let t: Result<u32, String> = ["1", "2"]
        .iter()
        .map(|s| s.parse::<u32>().map_err(|e| e.to_string()))
        .sum();
    println!("{o:?} {r:?} {p:?} {t:?}");
    let r: Result<u32, &str> = [Ok(5), Err("bad"), Ok(2)].into_iter().product();
    println!("{r:?}");
}
