use std::collections::BTreeMap;
type Res<T> = Result<T, u8>;
// Result carries the iterator item type through the fallible map.
// Each Into::into needs the corresponding type from the destination map.
struct Owned(u32);
#[derive(Debug, Ord, PartialOrd, PartialEq, Eq)]
struct Val(u32);
impl From<Owned> for Val {
    fn from(o: Owned) -> Self {
        Val(o.0)
    }
}
impl Val {
    fn to_own(&self) -> Res<Owned> {
        Ok(Owned(self.0))
    }
}
struct Dict {
    map: BTreeMap<Val, Val>,
}
impl Dict {
    fn copy(&self) -> Res<Dict> {
        Ok(Dict {
            map: self
                .map
                .iter()
                .map(|(k, v)| Ok((k.to_own().map(Into::into)?, v.to_own().map(Into::into)?)))
                .collect::<Res<_>>()?,
        })
    }
}
fn main() {
    let mut d = Dict {
        map: BTreeMap::new(),
    };
    d.map.insert(Val(5), Val(6));
    let r = d.copy().unwrap();
    println!("{:?}", r.map);
}
