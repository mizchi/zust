struct Pair {
    x: u64,
    y: u64,
}

fn main() {
    let mut pair = Pair { x: 17, y: 25 };
    unsafe {
        core::arch::asm!("/* {0} {1} */", inout(reg) pair.x => pair.y, inout(reg) pair.y => pair.x);
    }
    assert_eq!(pair.x, 25);
    assert_eq!(pair.y, 17);
    let address: *const u64;
    unsafe {
        core::arch::asm!("/* {0} */", inlateout(reg) &pair.x => address);
        assert_eq!(*address, 25);
    }
}
