struct Cell<T>(T);
impl<T: Copy> Cell<T> {
    fn read(&self) -> T {
        self.0
    }

    #[inline(always)]
    fn update(&mut self, read: T) {
        self.0 = read;
    }
}

fn main() {
    let pos = std::io::Cursor::<Vec<u8>>::position;
    let mut c = std::io::Cursor::new(vec![1u8, 2, 3]);
    c.set_position(2);
    println!("{}", pos(&c));

    let read = Cell::<u8>::read;
    let mut cell = Cell(3u8);
    cell.update(7);
    println!("{}", read(&cell));
}
