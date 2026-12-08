struct Variants<'a> {
    remaining: Box<dyn Iterator<Item = &'a String> + 'a>,
}

impl<'a> Iterator for Variants<'a> {
    type Item = &'a String;

    fn next(&mut self) -> Option<Self::Item> {
        self.remaining.next()
    }
}

fn expand(values: &[String]) -> Vec<String> {
    let attrs: Vec<_> = values.iter().cloned().collect();
    Variants { remaining: Box::new(values.iter()) }
        .zip(&attrs)
        .map(|(_, attr)| attr.clone())
        .collect()
}

fn main() {
    let values = expand(&[String::from("decoded")]);
    println!("{}", values[0]);
}
