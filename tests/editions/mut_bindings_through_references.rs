// `mut n` in a pattern that goes through a reference binds by value again (an error in edition 2024): the elements of
// what is made of it are of its own type, not references
#[derive(Debug, Clone)]
enum E<'a> { L { n: Option<&'a u8>, k: u8 }, T(u8, &'a str), S(String) }
fn main() {
    let t = (1u8, String::from("a")); let (mut n, s) = &t; n += 1; println!("{n} {s} {}", t.0);
    let mut t = (1u8, String::from("a")); { let (mut n, s) = &mut t; n += 1; s.push('b'); println!("{n}"); } println!("{t:?}");
    for (i, mut n) in &[(1, 2u8), (3, 4)] { n *= 2; let v = vec![n]; println!("{i} {v:?}"); }
    let mut v = vec![(1u8, 2u8)]; for (mut a, b) in v.iter_mut() { a += 1; *b += a; let w = vec![a]; println!("{w:?}"); } println!("{v:?}");
    let x = 5u8; let mut e = E::L { n: Some(&x), k: 1 }; if let E::L { mut n, k } = &mut e { let mut r = Vec::new(); while let Some(c) = n { r.push(c); n = None; } *k += 1; println!("{r:?}"); } println!("{e:?}");
    let e = E::T(3, "xy"); let r = match &e { E::T(mut a, mut b) => { a += 1; b = &b[1..]; let p = (a, b); p } _ => (0, "") }; println!("{r:?}");
    let f = |&(mut a, b): &(u8, u8)| { a += b; vec![a] }; println!("{:?}", f(&(1, 2)));
    let g = |(mut a, b): &(u8, u8)| { a += b; vec![a] }; println!("{:?}", g(&(1, 2)));
    let o = Some(3u8); let h = match &o { Some(mut z) => { z += 1; Some(z) } None => None }; println!("{h:?}");
    let o = [1u8, 2, 3]; if let [mut a, b, rest @ ..] = &o { a += *b; let v = vec![a]; println!("{v:?} {rest:?}"); }
    let o = Some(Some(3u8)); while let Some(Some(mut z)) = &o { z += 1; let v: Vec<u8> = vec![z]; println!("{v:?}"); break; }
    let o = (Some("a"), 1u8); let (mut q, _) = &o; let mut l = vec![]; while let Some(c) = q.take() { l.push(c); } println!("{l:?} {o:?}");
    let m = [(1u8, "b"), (0, "a")]; let v: Vec<_> = m.iter().map(|(mut a, b)| { a += 1; (a, b) }).collect(); println!("{v:?}");
    let E::S(s) = &E::S("q".into()) else { return }; println!("{s}");
}
