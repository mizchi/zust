const TEXT: &str = "héllo";
static PART: &str = TEXT.split_at(2).0;
fn main() {
    println!("{PART:?}");
}
