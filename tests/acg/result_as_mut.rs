fn set(result: &mut Result<u32, String>) -> Option<&mut u32> {
    result.as_mut().ok().map(|value| {
        *value += 1;
        value
    })
}

fn main() {
    let mut good: Result<u32, String> = Ok(10);
    *set(&mut good).unwrap() += 5;
    let mut failed: Result<u32, String> = Err(String::from("failed"));
    failed.as_mut().unwrap_err().push('!');
    println!("{} {}", good.unwrap(), failed.unwrap_err());
}
