use std::borrow::Cow;
use std::collections::VecDeque;
use std::ffi::OsStr;

#[derive(Clone, Debug)]
struct Data {
    n: u32,
}

struct Entry<'a> {
    data: Cow<'a, Data>,
}

impl Entry<'_> {
    fn get(&self) -> &Data {
        self.data.as_ref()
    }
}

fn main() {
    let mut queue: VecDeque<Cow<OsStr>> = VecDeque::new();
    queue.push_back(Cow::Borrowed(OsStr::new(".")));
    queue.push_back(Cow::Borrowed(OsStr::new("a")));
    let mut kept = 0;
    while let Some(component) = queue.pop_front() {
        if component.is_empty() || component == OsStr::new(".") {
            continue;
        }
        kept += 1;
    }
    let d = Data { n: 4 };
    let e = Entry { data: Cow::Borrowed(&d) };
    let f = Entry { data: Cow::Owned(Data { n: 9 }) };
    println!("{kept} {} {}", e.get().n, f.get().n);
}
