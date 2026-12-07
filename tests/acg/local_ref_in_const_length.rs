fn array() -> [u8; {
    let length = 3usize;
    let reference: &'_ usize = &length;
    *reference
}] {
    [7; 3]
}

fn main() {
    let values = [5u8; {
        let length = 4usize;
        let reference: &'_ usize = &length;
        *reference
    }];
    println!("{} {}", array().len(), values.len());
}
