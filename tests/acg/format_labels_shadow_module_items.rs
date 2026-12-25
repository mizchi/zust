const COUNT: u32 = 8;
fn details() -> i32 {
    7
}
mod m {
    const COUNT: u32 = 5;
    fn details() -> i32 {
        42
    }
    pub fn run() {
        println!(
            "{a}:{details}:{COUNT}",
            a = 3,
            details = details(),
            COUNT = COUNT + 1
        );
        println!("{COUNT} {}", format!("{details}", details = details()));
        println!("{:?}", COUNT == 5);
    }
}
fn main() {
    m::run();
    println!("{} {}", COUNT, details());
}
