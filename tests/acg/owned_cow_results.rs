use std::{borrow::Cow, iter::Peekable};
fn display(cp: u32) -> (Cow<'static, str>, bool) {
    let ch = char::from_u32(cp).unwrap();
    let result = match cp {
        9 => Cow::Borrowed(r"\t"),
        10 => Cow::Owned(ch.to_string()),
        _ => {
            let hex = &format!("{cp:04X}");
            if hex.len() <= 4 {
                Cow::Owned(format!(r"\u{hex}"))
            } else {
                Cow::Owned(format!(r"\u{{{hex}}}"))
            }
        }
    };
    (result, false)
}

fn pair(a: &u8, b: Option<&u8>) -> (Cow<'static, str>, bool) {
    (Cow::Owned(a.to_string()), b == Some(&0))
}
fn as_num(v: &u8) -> Option<&u8> {
    Some(v)
}
fn next(iter: &mut Peekable<std::slice::Iter<'_, u8>>) -> Option<Cow<'static, str>> {
    let x = iter.next()?;
    let peek = iter.peek().and_then(|it| as_num(it));
    let (result, eat) = pair(x, peek);
    if eat {
        iter.next();
    }
    Some(result)
}

fn main() {
    for n in [9, 65, 0x1f34f] {
        println!("{}", display(n).0);
    }
    let v = vec![3, 0, 5];
    let mut it = v.iter().peekable();
    println!("{} {}", next(&mut it).unwrap(), next(&mut it).unwrap());
}
