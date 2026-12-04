#[repr(C)]
struct Tail<T: ?Sized>(u8, T);

trait ReadRank {
    fn rank(&self) -> u8;
}
impl ReadRank for u8 {
    fn rank(&self) -> u8 { *self }
}

fn main() {
    let value = Tail(8, [1u8, 2, 3]);
    let borrowed = &value as &Tail<[u8]>;
    assert_eq!(borrowed.0, 8);
    assert_eq!(borrowed.1.len(), 3);
    let raw = &value as *const Tail<[u8]>;
    assert_eq!(raw as *const u8, &value.0 as *const u8);

    let array = [2, 4, 6];
    let raw_slice: *const [u8] = &raw const array;
    assert_eq!(std::mem::size_of_val(&array), 3);
    assert_eq!(unsafe { (&*raw_slice)[1] }, 4);

    let rank = 3u8;
    let raw_trait = &rank as *const dyn ReadRank;
    assert_eq!(unsafe { (&*raw_trait).rank() }, 3);
}
