struct Buffer {
    data: [u8; 4],
    filled: usize,
}

impl Buffer {
    fn finish(mut self) -> [u8; 4] {
        for byte in &mut self.data[self.filled..] {
            *byte = 0;
        }
        self.data
    }
}

fn main() {
    let buffer = Buffer {
        data: [7, 9, 1, 3],
        filled: 2,
    };
    println!("{:?}", buffer.finish());
}
