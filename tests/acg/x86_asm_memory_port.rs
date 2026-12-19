#[cfg(target_arch = "x86_64")]
mod x86 {
    use std::arch::asm;

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn read_port(port: u16) -> u8 {
        let value: u8;
        unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nostack, nomem, preserves_flags)) };
        value
    }

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn write_port(port: u16, value: u16) {
        unsafe { asm!("out dx, ax", in("dx") port, in("ax") value, options(nostack, nomem, preserves_flags)) };
    }

    pub fn check() {
        let mut low = 0u8;
        let address = &mut low as *mut u8;
        let actual: u8;
        unsafe {
            asm!("mov [{}], {}", in(reg) address, in(reg_byte) 0xe1u8);
            asm!("mov {}, [{}]", out(reg_byte) actual, in(reg) address);
        }
        assert_eq!(low, 0xe1);
        assert_eq!(actual, 0xe1);

        let mut wide = 0u64;
        let address = &mut wide as *mut u64;
        let actual: u64;
        unsafe {
            asm!("mov [{}], {:r}", in(reg) address, in(reg) 0x0123456789abcdefu64);
            asm!("mov {:r}, [{}]", out(reg) actual, in(reg) address);
        }
        assert_eq!(wide, 0x0123456789abcdef);
        assert_eq!(actual, 0x0123456789abcdef);

        let (first, second) = (17u8, 34u8);
        let output_index = std::cell::Cell::new(1usize);
        let mut result = [0u8; 2];
        unsafe {
            asm!(
                "mov {}, [{}]",
                out(reg_byte) result[{ output_index.set(0); output_index.get() }],
                in(reg) if output_index.get() == 0 { &first as *const u8 } else { &second as *const u8 },
            );
        }
        assert_eq!(result, [17, 0]);
    }
}

fn main() {
    #[cfg(target_arch = "x86_64")]
    {
        assert_ne!(std::hint::black_box(x86::read_port as *const () as usize), 0);
        assert_ne!(std::hint::black_box(x86::write_port as *const () as usize), 0);
        x86::check();
    }
}
