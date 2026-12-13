trait Marker {
    fn byte(&self) -> u8;
}

impl Marker for u8 {
    fn byte(&self) -> u8 { *self }
}

trait BoxRaw {
    fn into_raw(self) -> *mut dyn Marker;
}

impl BoxRaw for Box<dyn Marker> {
    fn into_raw(self) -> *mut dyn Marker {
        Box::into_raw(self)
    }
}

fn round_trip(bytes: Box<[u8]>) -> Box<[u8]> {
    let raw = Box::into_raw(bytes);
    unsafe { Box::from_raw(raw) }
}

fn main() {
    let boxed: Box<dyn Marker> = Box::new(7u8);
    let boxed = unsafe { Box::from_raw(BoxRaw::into_raw(boxed)) };
    let data = round_trip(vec![1u8, 2, 3].into_boxed_slice());
    let c = std::ffi::CString::new("abc").unwrap().into_boxed_c_str();
    assert_eq!(boxed.byte(), 7);
    assert_eq!(&*data, &[1, 2, 3]);
    println!("{}", c.to_str().unwrap());
}
