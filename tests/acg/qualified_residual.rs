mod export {
    pub use core::result::Result::Ok;
    pub use std::string::ToString;
}

fn rejected<T>(reason: &str) -> Result<T, String> {
    Err(reason.to_string())
}
fn attempt(valid: bool) -> Result<u32, String> {
    if !valid {
        rejected("invalid")?;
    }
    let n = 42u32;
    let v: Result<&u32, String> = Ok(&n);
    let result = v.and_then(crate::export::Ok)?;
    println!("{}", crate::export::ToString::to_string(result));
    Ok(*result)
}
fn main() {
    println!("{:?}", attempt(true));
    println!("{:?}", attempt(false));
}
