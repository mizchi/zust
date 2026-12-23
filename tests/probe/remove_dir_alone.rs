// fs::remove_dir in a program without create_dir. (/dev/null is no directory: nothing can be there)
fn main() {
    println!("{}", std::fs::remove_dir("/dev/null/x").is_err());
}
