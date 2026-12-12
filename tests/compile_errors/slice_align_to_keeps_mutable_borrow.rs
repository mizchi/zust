fn main() {
    let mut data = [0u8; 4];
    let (_, middle, _) = unsafe { data.align_to_mut::<u16>() };
    data[0] = 99;
    println!("{}", middle.len());
}
