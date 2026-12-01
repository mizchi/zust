// A static array a block computes with a loop and a number's method (miniz_oxide's REVERSED_BITS_LOOKUP)
fn reverse_bits(n: u16) -> u16 {
    static REVERSED_BITS_LOOKUP: [u16; 512] = {
        let mut table = [0; 512];
        let mut i = 0;
        while i < 512 {
            table[i] = (i as u16).reverse_bits();
            i += 1;
        }
        table
    };
    REVERSED_BITS_LOOKUP[n as usize]
}
static SQUARES: [u32; 6] = {
    let mut t = [0u32; 6];
    let mut i = 0;
    while i < 6 {
        t[i] = (i as u32).pow(2) + (i as u32).leading_zeros() % 3 + (i as u32).wrapping_sub(1).count_ones() + u32::MAX.rotate_left(i as u32) % 7;
        i += 1;
    }
    t
};
fn main() {
    println!("{} {} {} {:?}", reverse_bits(1), reverse_bits(3), reverse_bits(511), SQUARES);
}
