// `Word::from_le_bytes` as a fn value with `type Word = u32;`, and a path with spaces around `::`
type Word = u32;
type Half = f32;
fn main() {
    let f: fn([u8; 4]) -> u32 = Word::from_le_bytes;
    let g: fn([u8; 2]) -> u16 = u16 :: from_be_bytes;
    let h: fn([u8; 4]) -> f32 = Half::from_le_bytes;
    let v: Vec<Word> = [[1u8, 0, 0, 0], [0, 1, 0, 0]].into_iter().map(Word::from_ne_bytes).collect();
    println!("{} {} {} {:?}", f([1, 1, 0, 0]), g([1, 2]), h(1.5f32.to_le_bytes()), v);
}
