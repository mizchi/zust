const fn replace<T: Copy, const N: usize>(mut dst: [T; N], src: &[T], start: usize) -> [T; N] {
    let mut i = 0;
    while i < src.len() {
        dst[i + start] = src[i];
        i += 1;
    }
    dst
}

struct Data {
    bytes: [i8; 4],
}

const fn data(src: &[i8]) -> Data {
    let bytes = [0; 4];
    let bytes = replace(bytes, src, 1);
    Data { bytes }
}

fn main() {
    let value = data(&[-3, 4]);
    println!("{} {} {} {}", value.bytes[0], value.bytes[1], value.bytes[2], value.bytes[3]);
}
