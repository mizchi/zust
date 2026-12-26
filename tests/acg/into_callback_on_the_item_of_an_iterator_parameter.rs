// `.map(Into::into)` on the items of an `I: IntoIterator` whose `I::Item: Into<Kvm>`, given an iterator (not a
// collection): `I::Item` is the iterator's Item, by std's blanket `impl<I: Iterator> IntoIterator for I`, and its
// where clause says what the callback gives, which Baggage's three FromIterator impls do not
#[derive(Debug)]
struct Kvm {
    key: String,
    value: String,
}

impl Kvm {
    fn new(key: &str, value: &str) -> Self {
        Kvm { key: key.to_owned(), value: value.to_owned() }
    }
}

#[derive(Debug, Default)]
struct Baggage {
    items: Vec<Kvm>,
}

impl FromIterator<Kvm> for Baggage {
    fn from_iter<I: IntoIterator<Item = Kvm>>(iter: I) -> Self {
        let mut baggage = Baggage::default();
        for kvm in iter {
            baggage.items.push(kvm);
        }
        baggage
    }
}

struct Pair(&'static str, &'static str);

impl FromIterator<Pair> for Baggage {
    fn from_iter<I: IntoIterator<Item = Pair>>(iter: I) -> Self {
        iter.into_iter().map(|p| Kvm::new(p.0, p.1)).collect()
    }
}

impl FromIterator<(String, String)> for Baggage {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(iter: I) -> Self {
        iter.into_iter().map(|(k, v)| Kvm::new(&k, &v)).collect()
    }
}

impl From<Pair> for Kvm {
    fn from(p: Pair) -> Self {
        Kvm::new(p.0, p.1)
    }
}

impl<I> From<I> for Baggage
where
    I: IntoIterator,
    I::Item: Into<Kvm>,
{
    fn from(value: I) -> Self {
        value.into_iter().map(Into::into).collect()
    }
}

fn with_baggage<T: Into<Baggage>>(baggage: T) -> Baggage {
    baggage.into()
}

fn show(b: &Baggage) {
    let parts: Vec<String> = b.items.iter().map(|kv| format!("{}={}", kv.key, kv.value)).collect();
    println!("{} [{}]", b.items.len(), parts.join(","));
}

fn main() {
    let header = "a=1,b=2,bad, c = 3 ";
    let parsed = with_baggage(header.split(',').take(10).filter_map(|kv| {
        let mut iter = kv.split('=');
        if let (Some(name), Some(value)) = (iter.next(), iter.next()) {
            Some(Kvm::new(name.trim(), value.trim()))
        } else {
            None
        }
    }));
    show(&parsed);
    let pairs: Baggage = vec![Pair("x", "y"), Pair("z", "w")].into_iter().into();
    show(&pairs);
    let kept = with_baggage(vec![Kvm::new("k", "v"), Kvm::new("", "drop")].into_iter().filter(|kv| !kv.key.is_empty()));
    show(&kept);
    let collection = with_baggage(vec![Pair("p", "q")]);
    show(&collection);
    let tuples: Baggage = vec![("t".to_string(), "u".to_string())].into_iter().collect();
    show(&tuples);
}
