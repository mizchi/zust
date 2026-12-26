static KEYS: &[&str] = &["alpha", "beta", "gamma"];
static PREFIX: &[&str] = KEYS.split_at(KEYS.len() - 1).0;
static SUFFIX: &[&str] = KEYS.split_at(KEYS.len() - 1).1;
static EMPTY: &[&str] = KEYS.split_at(0).0;
static END: &[&str] = KEYS.split_at(KEYS.len()).1;

fn main() {
    println!("{:?} {:?} {} {}", PREFIX, SUFFIX, EMPTY.len(), END.len());
    println!("{}", std::ptr::eq(PREFIX.as_ptr(), KEYS.as_ptr()));
    println!("{}", std::ptr::eq(SUFFIX.as_ptr(), unsafe { KEYS.as_ptr().add(2) }));
}
