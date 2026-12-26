// Borrows made in exclusive arms of a `match` or an `if`, which the value after it holds either of, returned for a
// named lifetime, where rustc accepts it: neither borrow is made while the other is live.

// (tendril's `Utf8DecodeState::try_to_complete_codepoint`: `Err(self.take_buffer())` and
// `Ok(unsafe { str::from_utf8_unchecked(self.take_buffer()) })` in two arms, with `take_buffer(&mut self) -> &[u8]`)
enum Completion { NotEnoughInput, Malformed, Valid }
struct Decoder { buffer: [u8; 4], len: u8 }
impl Decoder {
    fn take_buffer(&mut self) -> &[u8] {
        let n = self.len as usize;
        self.len = 0;
        &self.buffer[..n]
    }
    fn offsets(&mut self, input: &[u8]) -> (usize, Completion) {
        match input.first() {
            None => (0, Completion::NotEnoughInput),
            Some(&b) if b >= 0x80 => (1, Completion::Malformed),
            Some(_) => (1, Completion::Valid),
        }
    }
    fn try_to_complete<'input>(&mut self, input: &'input [u8]) -> Option<(Result<&str, &[u8]>, &'input [u8])> {
        let (consumed, completion) = self.offsets(input);
        let result = match completion {
            Completion::NotEnoughInput => return None,
            Completion::Malformed => Err(self.take_buffer()),
            Completion::Valid => Ok(unsafe { std::str::from_utf8_unchecked(self.take_buffer()) }),
        };
        let remaining = &input[consumed..];
        Some((result, remaining))
    }
}

// (the same with an `if`, and through a reborrow of a parameter)
fn either<'a>(x: &'a mut i32, k: bool) -> Result<&'a mut i32, &'a mut i32> {
    let r = if k { Err(&mut *x) } else { Ok(&mut *x) };
    r
}
fn pick<'a>(v: &'a mut Vec<u8>, k: u8) -> Option<&'a mut u8> {
    let r = match k {
        0 => v.first_mut(),
        _ => v.last_mut(),
    };
    r
}

fn main() {
    let mut d = Decoder { buffer: *b"ab\xffd", len: 2 };
    println!("{:?}", d.try_to_complete(b"xy"));
    d.len = 3;
    println!("{:?}", d.try_to_complete(b"\x80z"));
    println!("{:?}", d.try_to_complete(b""));
    let mut x = 1;
    println!("{:?}", either(&mut x, true));
    let mut v = vec![1u8, 2];
    if let Some(e) = pick(&mut v, 1) { *e += 1; }
    let first = pick(&mut v, 0).copied();
    println!("{:?} {:?}", first, v);
}
