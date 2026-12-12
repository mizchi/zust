#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn main() {
    use std::arch::asm;

    unsafe extern "C" {
        fn getpid() -> i32;
        fn munmap(address: *mut u8, len: usize) -> i32;
    }

    fn pid(raw: *mut u8) -> i32 {
        raw as usize as i32
    }

    let process;
    unsafe {
        asm!(
            "syscall", inlateout("rax") 39usize as *mut u8 => process,
            lateout("rcx") _, lateout("r11") _, options(nostack, preserves_flags, readonly),
        );
    }
    assert_eq!(pid(process), unsafe { getpid() });

    let bad_fd: isize;
    unsafe {
        asm!(
            "syscall", inlateout("rax") 3usize => bad_fd, in("rdi") -1isize,
            lateout("rcx") _, lateout("r11") _, options(nostack, preserves_flags),
        );
    }
    assert_eq!(bad_fd, -9);

    let address: *mut u8;
    unsafe {
        asm!(
            "syscall", inlateout("rax") 9usize => address,
            in("rdi") 0usize, in("rsi") 4096usize, in("rdx") 3usize,
            in("r10") 0x22usize, in("r8") -1isize, in("r9") 0usize,
            lateout("rcx") _, lateout("r11") _, options(nostack),
        );
    }
    assert!((address as isize) > 0);
    unsafe {
        *address = 42;
        assert_eq!(*address, 42);
        assert_eq!(munmap(address, 4096), 0);
    }
    unsafe {
        asm!(
            "syscall", "ud2", in("rax") 231usize, in("rdi") 0usize,
            options(nostack, noreturn),
        );
    }
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn main() {}
