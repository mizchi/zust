fn takes_array(values: [u16; 4]) -> u16 {
    values[0]
}

fn return_array() -> [u8; 3] {
    let values: [u8; _] = [6; _];
    values
}

fn main() {
    assert_eq!(return_array(), [6; _]);
    assert_eq!(takes_array([12; _]), 12);
    let [a, b]: [u32; _] = [1, 2];
    assert_eq!(a + b, 3);
    let values: [u32; _];
    values = [5; 3];
    assert_eq!(values, [5; 3]);
    let _: [u8; _] = [20; 2];
}
