struct Object<'data>(&'data [u8]);
impl<'data> Object<'data> {
    fn section(&self, _stash: &'data (), index: usize) -> Option<&'data [u8]> {
        self.0.get(index..)
    }
}
struct SectionId(usize);
impl SectionId {
    fn index(self) -> Option<usize> {
        Some(self.0)
    }
}
struct Sections<T>(T);
impl<T> Sections<T> {
    fn load<F, E>(mut get: F) -> Result<Self, E>
    where
        F: FnMut(SectionId) -> Result<T, E>,
    {
        Ok(Self(get(SectionId(1))?))
    }
}

fn load<'data>(stash: &'data (), bytes: &'data [u8]) -> Option<Sections<&'data [u8]>> {
    let object = Object(bytes);
    let result = Sections::load(|id| -> Result<_, ()> {
        let data = id
            .index()
            .and_then(|idx| object.section(stash, idx))
            .unwrap_or(&[]);
        Ok(data)
    })
    .ok()?;
    Some(result)
}

fn main() {
    println!("{}", load(&(), b"ab").unwrap().0[0]);
}
