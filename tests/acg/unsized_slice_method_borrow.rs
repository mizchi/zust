struct Bytes<T: ?Sized>(T);

impl Bytes<[u8]> {
    fn split_mut(&mut self) -> (&mut [u8], &mut [u8]) {
        self.0.split_at_mut(2)
    }

    fn split_mut_checked(&mut self, mid: usize) -> Option<(&mut [u8], &mut [u8])> {
        self.0.split_at_mut_checked(mid)
    }
}

fn main() {
    let mut data = Bytes([1u8, 2, 3, 4]);
    let view: &mut Bytes<[u8]> = &mut data;
    let (first, second) = view.split_mut();
    first[0] = 7;
    second[0] = 9;
    assert!(view.split_mut_checked(5).is_none());
    assert_eq!(view.split_mut_checked(2).unwrap().1[0], 9);
    println!("{:?}", data.0);
}
