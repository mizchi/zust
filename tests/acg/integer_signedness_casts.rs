const BYTE: u8 = (-2i8).cast_unsigned();
const WORD: i16 = u16::cast_signed(65533);

fn main() {
    let byte = i8::cast_unsigned(-4);
    let word = 65531u16.cast_signed();
    let wide = (&i128::MIN).cast_unsigned();
    let pointer = usize::MAX.cast_signed();
    println!("{BYTE} {WORD} {byte} {word} {wide} {pointer}");
}
