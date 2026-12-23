static ALL: &[&str] = &["a", "b"];
static PART: &[&str] = ALL.split_at(ALL.len() + 1).0;
fn main() {
    println!("{PART:?}");
}
