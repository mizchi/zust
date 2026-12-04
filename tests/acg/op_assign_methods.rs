// the compound assignment traits' methods on numbers: `n.bitand_assign(mask)` is `n &= mask`
use std::ops::{AddAssign, BitAndAssign, BitOrAssign, BitXorAssign, DivAssign, MulAssign, RemAssign, ShlAssign, ShrAssign, SubAssign};
fn clear(word: &mut usize, mask: usize) {
    word.bitand_assign(!mask);
}
fn main() {
    let mut n = 0b1110usize;
    n.bitand_assign(0b0111);
    n.bitor_assign(0b1000_0000);
    n.add_assign(1);
    n.shl_assign(1u32);
    println!("{n}");
    n.bitxor_assign(0b11);
    n.shr_assign(1u32);
    n.sub_assign(4);
    n.mul_assign(3);
    n.div_assign(2);
    n.rem_assign(100);
    println!("{n}");
    clear(&mut n, 0b1);
    println!("{n}");
    let mut words = [0xffusize, 0xf0];
    words[1].bitor_assign(0x0f);
    clear(&mut words[0], 0xf0);
    println!("{:?}", words);
    let mut f = 1.5f64;
    f.add_assign(2.0);
    f.mul_assign(2.0);
    println!("{f}");

    let mut words = [7u32, 15];
    let mut i = 0;
    words[i].bitand_assign({ i = 1; 5 });
    println!("{words:?} {i}");
}
