fn main() {
    let alternate = std::env::args().len() == 200;
    let mut bytes = [3u8, 4];
    let borrowed = loop {
        if alternate {
            break &mut bytes[0];
        }
        break &mut bytes[1];
    };
    bytes[0] = 9;
    *borrowed += 1;
    assert_eq!(*borrowed, 5);
}
