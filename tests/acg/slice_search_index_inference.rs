fn index_of(values: &[u16], value: u16) -> (u8, u8) {
    match values.binary_search(&value) {
        Ok(index) => {
            let row = (index / 2) + (0x81 + 0x2F);
            let column = (index % 2) + 0xA1;
            (row as u8, column as u8)
        }
        Err(_) => (0, 0),
    }
}

fn main() {
    let values = [11, 22, 33, 44];
    println!("{:?} {:?}", index_of(&values, 44), index_of(&values, 21));
}
