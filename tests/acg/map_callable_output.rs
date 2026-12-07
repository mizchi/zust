use std::iter::Map;

trait Build {
    type Output: Iterator;
    fn finish(self) -> Self::Output;
}

struct Mapper<'a, F> {
    values: &'a [u8],
    callback: F,
}

impl<'a, F> Build for Mapper<'a, F>
where
    F: FnMut(&'a u8) -> u16,
{
    type Output = Map<std::slice::Iter<'a, u8>, F>;

    fn finish(self) -> Self::Output {
        self.values.iter().map(self.callback)
    }
}

fn transform<'a, F>(values: &'a [u8], f: F) -> Map<std::slice::Iter<'a, u8>, F>
where
    F: FnMut(&'a u8) -> String,
{
    values.iter().map(f)
}

fn main() {
    let values = [2u8, 5, 8];
    let mapper = Mapper { values: &values, callback: |v: &u8| *v as u16 + 1 };
    let mapped: Vec<u16> = mapper.finish().collect();
    let text: Vec<String> = transform(&values, |v| format!("{v}!")).collect();
    println!("{:?} {:?}", mapped, text);
}
