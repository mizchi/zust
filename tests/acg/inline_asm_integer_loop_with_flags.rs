// x86-64 integer instructions by inline assembly with local labels, jumps and flags (lzma-rust2's
// decode_direct_bits_x86_64), beside the same loop in Rust: the same results
const SHIFT_BITS: u32 = 8;
struct Dec { range: u32, code: u32, buf: Vec<u8>, pos: usize }
impl Dec {
    fn plain(&mut self, mut count: u32) -> i32 {
        let mut result = 0i32;
        loop {
            if self.range < 0x0100_0000 {
                self.code = (self.code << SHIFT_BITS) | self.buf[self.pos.min(self.buf.len() - 1)] as u32;
                self.range <<= SHIFT_BITS;
                self.pos += 1;
            }
            self.range >>= 1;
            let t = self.code.wrapping_sub(self.range);
            let bit = (t >> 31) as i32 ^ 1;
            if bit == 1 { self.code = t; }
            result = (result << 1) | bit;
            count -= 1;
            if count == 0 { break; }
        }
        result
    }
    fn asm(&mut self, count: u32) -> i32 {
        unsafe {
            let mut result: i32 = 0;
            let mut pos = self.pos;
            let buf = &self.buf;
            let buf_ptr = buf.as_ptr();
            let limit = buf.len() - 1;
            core::arch::asm!(r#"
                2:
                    // result = result << 1
                    shl    {result:e}, 1
                    lea    {result_bit1:e}, [{result:e} + 1]
                    cmp    {range:e}, {top_value}
                    jae    3f
                    shl    {code:e}, {shift_bits}
                    shl    {range:e}, {shift_bits}
                    mov    {clamped_pos}, {pos}
                    cmp    {clamped_pos}, {limit}
                    cmovg  {clamped_pos}, {limit}
                    movzx  {tmp_byte:e}, byte ptr [{buf_ptr} + {clamped_pos}]
                    or     {code:e}, {tmp_byte:e}
                    inc    {pos}
                3:
                    shr    {range:e}, 1
                    mov    {tmp_code:e}, {code:e}
                    sub    {code:e}, {range:e}
                    cmovs  {code:e}, {tmp_code:e}
                    cmovns {result:e}, {result_bit1:e}
                    dec    {count:e}
                    jnz    2b
                "#,
                range = inout(reg) self.range,
                code = inout(reg) self.code,
                pos = inout(reg) pos,
                count = inout(reg) count => _,
                result = inout(reg) result,
                buf_ptr = in(reg) buf_ptr,
                limit = in(reg) limit,
                tmp_code = out(reg) _,
                result_bit1 = out(reg) _,
                clamped_pos = out(reg) _,
                tmp_byte = out(reg) _,
                top_value = const 0x0100_0000,
                shift_bits = const SHIFT_BITS,
                options(nostack, readonly, pure)
            );
            self.pos = pos.min(self.buf.len());
            result
        }
    }
}
fn main() {
    let data: Vec<u8> = (0..64u32).map(|i| (i * 37 + 11) as u8).collect();
    for count in [1u32, 5, 13, 26, 31] {
        let mut a = Dec { range: 0x1234_5678, code: 0x0765_4321, buf: data.clone(), pos: 3 };
        let mut b = Dec { range: 0x1234_5678, code: 0x0765_4321, buf: data.clone(), pos: 3 };
        let (x, y) = (a.plain(count), b.asm(count));
        println!("{count}: {x} {y} {} {} {:x} {:x} {:x} {:x}", a.pos, b.pos, a.range, b.range, a.code, b.code);
    }
    let mut s: u64 = 5;
    let mut flags: u64;
    unsafe {
        core::arch::asm!("add {s}, {k}", "sub {s}, 1", "xor {f:e}, {f:e}", "cmp {s}, 10", "jb 4f", "mov {f}, 7", "4:",
            s = inout(reg) s, k = in(reg) 6u64, f = out(reg) flags, options(pure, nomem, nostack));
    }
    println!("{s} {flags}");
}
