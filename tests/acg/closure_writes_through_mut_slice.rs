// A closure that writes `spans[i]` and reads `spans.len()` of a `spans: &mut [u8]` it captures: a unique borrow of
// `*spans`, which needs no `mut spans` (syn's token.rs punct_helper)
#[derive(Clone, Copy)]
pub struct Cursor<'a> {
    pub s: &'a [u8],
}
impl<'a> Cursor<'a> {
    pub fn punct(self) -> Option<(u8, Cursor<'a>)> {
        let (&b, rest) = self.s.split_first()?;
        Some((b, Cursor { s: rest }))
    }
}
fn step<'c, R>(c: Cursor<'c>, f: impl FnOnce(&Cursor<'c>) -> Result<(R, Cursor<'c>), String>) -> Result<R, String> {
    f(&c).map(|(r, _)| r)
}
fn punct_helper(c: Cursor, token: &str, spans: &mut [u8]) -> Result<(), String> {
    step(c, |cursor| {
        let mut cursor = *cursor;
        assert_eq!(token.len(), spans.len());
        for (i, ch) in token.chars().enumerate() {
            match cursor.punct() {
                Some((p, rest)) => {
                    spans[i] = p;
                    if p as char != ch {
                        break;
                    } else if i == token.len() - 1 {
                        return Ok(((), rest));
                    }
                    cursor = rest;
                }
                None => break,
            }
        }
        Err(format!("expected `{}`", token))
    })
}
fn main() {
    let src = b"+=x";
    let mut spans = [0u8; 2];
    let r = punct_helper(Cursor { s: src }, "+=", &mut spans);
    let r2 = punct_helper(Cursor { s: src }, "+-", &mut spans);
    println!("{:?} {:?} {:?}", r, r2, spans);

    let total = std::sync::Mutex::new(5u32);
    let update = || {
        if !total.is_poisoned() {
            let mut total = total.lock().unwrap();
            *total += 1;
            *total
        } else {
            0
        }
    };
    println!("{} {}", update(), total.lock().unwrap());
}
