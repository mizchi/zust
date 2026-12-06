fn marker() -> *const u32 { std::ptr::null() }
fn choose() -> u32 {
    let value = 31;
    let mut next: Option<&u32> = None;
    loop {
        let selected = match next.take() {
            Some(selected) => selected,
            None => {
                assert_eq!(marker(), std::ptr::null());
                next = Some(&value);
                continue;
            }
        };
        return *selected;
    }
}
fn main() { println!("{}", choose()); }
