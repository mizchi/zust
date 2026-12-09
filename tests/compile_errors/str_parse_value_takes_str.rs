fn main() {
    let _: fn(String) -> Result<u32, std::num::ParseIntError> = str::parse::<u32>;
}
