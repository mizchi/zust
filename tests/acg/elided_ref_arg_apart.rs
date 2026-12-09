// A reference argument of an elided lifetime to what holds no reference is not borrowed by a result whose
// lifetimes are all written, whatever the argument expression is (`x?`, a match, a block): the place it borrows can
// be assigned while the result lives (tracing-subscriber's `Scope::next`)
#[derive(Clone, Debug)]
struct Id(u32);

struct SpanRef<'a, R> {
    reg: &'a R,
    parent: Option<Id>,
}

trait LookupSpan<'a> {
    fn name(&self) -> &'static str;
    fn span(&'a self, id: &Id) -> Option<SpanRef<'a, Self>>
    where
        Self: Sized,
    {
        if id.0 == 0 {
            None
        } else {
            Some(SpanRef { reg: self, parent: if id.0 > 1 { Some(Id(id.0 - 1)) } else { None } })
        }
    }
}

struct Reg;
impl<'a> LookupSpan<'a> for Reg {
    fn name(&self) -> &'static str {
        "reg"
    }
}

struct Scope<'a, R> {
    registry: &'a R,
    next: Option<Id>,
}

impl<'a, R: LookupSpan<'a>> Iterator for Scope<'a, R> {
    type Item = SpanRef<'a, R>;
    fn next(&mut self) -> Option<Self::Item> {
        let curr = self.registry.span(self.next.as_ref()?)?;
        self.next = curr.parent.clone();
        Some(curr)
    }
}

struct Table {
    names: Vec<String>,
}

impl Table {
    fn get<'a>(&'a self, i: &usize) -> Option<&'a str> {
        self.names.get(*i).map(|s| s.as_str())
    }
}

fn main() {
    let r = Reg;
    let s = Scope { registry: &r, next: Some(Id(3)) };
    let names: Vec<String> = s.map(|x| format!("{}:{:?}", x.reg.name(), x.parent)).collect();
    println!("{}", names.join(" "));

    let t = Table { names: vec!["a".to_string(), "b".to_string()] };
    let mut at = Some(1usize);
    let got = t.get(match at.as_ref() {
        Some(i) => i,
        None => &0,
    });
    at = None;
    println!("{:?} {:?}", got, at);
    let mut k = 0usize;
    let first = t.get({
        let r = &k;
        r
    });
    k += 5;
    println!("{:?} {}", first, k);
}
