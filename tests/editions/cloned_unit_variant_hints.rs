fn select(input: Option<u8>) -> (Option<u16>, Option<u32>) {
    if let Some(value) = input && value > 0 {
        let mut small = None;
        let mut wide = None;
        if value > 2 {
            small = Some(u16::from(value) + 10);
            wide = Some(u32::from(value) + 100);
        }
        (small, wide)
    } else {
        (None, None)
    }
}

fn main() {
    println!("{:?} {:?} {:?}", select(None), select(Some(1)), select(Some(7)));
}
