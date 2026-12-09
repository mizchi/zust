// A reborrow of a field through a `&&T` local (`let s = &s0; let a = &s.f;`, darling's extract_option): it goes
// through two shared derefs, so it lives as long as what `*s` points to, not as long as the local s0 that s borrows
// (NLL's supporting prefixes stop at the first shared deref). Binding it to a local and returning that is fine.
enum Args { Angle(Vec<String>), Nothing }
struct Seg { arguments: Args, n: u32 }
struct Path { segments: Vec<Seg> }

fn by_let(p: &Path) -> Option<&Args> {
    let s0 = &p.segments[0];
    let s = &s0;
    let a = &s.arguments;
    Some(a)
}

fn by_explicit_derefs(p: &Path) -> &u32 {
    let s0 = &p.segments[0];
    let s = &s0;
    let n = &(**s).n;
    n
}

fn by_last(p: &Path) -> Option<&Args> {
    let x = &p.segments.last();
    let Some(s) = x else { return None };
    let a = &s.arguments;
    Some(a)
}

fn main() {
    let p = Path { segments: vec![Seg { arguments: Args::Angle(vec!["u8".into()]), n: 7 }, Seg { arguments: Args::Nothing, n: 9 }] };
    let show = |a: Option<&Args>| match a {
        Some(Args::Angle(v)) => format!("angle {}", v.join(",")),
        Some(Args::Nothing) => "nothing".to_string(),
        None => "none".to_string(),
    };
    println!("{} {} {}", show(by_let(&p)), by_explicit_derefs(&p), show(by_last(&p)));
}
