fn main() {
    let prefix = String::from("value=");
    let success: Result<u32, &str> = Ok(42);
    let value = success.map_or_else(
        |_| panic!("called the error handler for Ok"),
        move |value| prefix + &value.to_string(),
    );
    println!("{value}");

    let prefix = String::from("error=");
    let failure: Result<u32, &str> = Err("closed");
    let value = failure.map_or_else(
        move |error| prefix + error,
        |_| panic!("called the value handler for Err"),
    );
    println!("{value}");
}
