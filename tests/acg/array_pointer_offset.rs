use std::{mem, ptr};

struct Addr {
    family: u16,
    path: [i8; 108],
}

fn copy_into_addr(src: &[u8]) -> Addr {
    let mut sockaddr = unsafe { mem::zeroed::<Addr>() };
    sockaddr.family = 1;
    let mut offset = 0;
    let src = match src.split_first() {
        Some((&0, tail)) => {
            offset += 1;
            tail
        }
        _ => src,
    };
    assert!(offset + src.len() <= sockaddr.path.len());
    unsafe {
        ptr::copy_nonoverlapping(
            src.as_ptr(),
            sockaddr.path.as_mut_ptr().add(offset).cast(),
            src.len(),
        );
    }
    sockaddr
}

fn main() {
    let copied = copy_into_addr(&[0, b't', b'e', b's', b't']);
    assert_eq!(copied.family, 1);
    assert_eq!(&copied.path[..5], &[0, 116, 101, 115, 116]);
}
