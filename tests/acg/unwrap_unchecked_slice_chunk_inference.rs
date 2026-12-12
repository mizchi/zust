use std::mem::MaybeUninit;
struct Time;
impl Time {
    const DISPLAY_BUFFER_SIZE: usize = 7;
    fn fmt_into_buffer(self, buf: &mut [u8; Self::DISPLAY_BUFFER_SIZE]) -> usize {
        buf[0] = b'A';
        1
    }
}
fn convert(buf: &mut [u8; 12], len: usize) -> usize {
    Time.fmt_into_buffer(unsafe { buf[len + 1..].first_chunk_mut().unwrap_unchecked() })
}
fn main() {
    let mut buf = [0; 12];
    assert_eq!(convert(&mut buf, 3), 1);
    assert_eq!(buf[4], b'A');
}
