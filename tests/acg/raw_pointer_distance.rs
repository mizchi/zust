const DISTANCE: usize = {
    let data = [1u16, 2, 3];
    let base = data.as_ptr();
    unsafe { base.add(2).offset_from_unsigned(base) }
};

fn main() {
    let mut data = [0u32; 5];
    let base = data.as_mut_ptr();
    unsafe {
        let end = base.add(5);
        let forward = end.offset_from_unsigned(base.cast_const());
        let borrowed = &&end;
        let back = base.offset_from(end);
        assert_eq!(DISTANCE, 2);
        assert_eq!(forward, 5);
        assert_eq!(borrowed.offset_from_unsigned(base), 5);
        assert_eq!(back, -5);
        assert_eq!(end.offset_from_unsigned(end), 0);
    }
}
