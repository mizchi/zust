use std::pin::Pin;

fn failed() -> Result<(), Pin<Box<i32>>> {
    Err::<(), Box<i32>>(Box::new(33))?;
    Ok(())
}

fn main() {
    println!("{}", *failed().unwrap_err());
}
