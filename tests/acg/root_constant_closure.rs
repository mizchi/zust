mod errors {
    pub const WRONG: &str = "wrong";
}

fn main() {
    let report = || crate::errors::WRONG;
    println!("{}", report());
}
