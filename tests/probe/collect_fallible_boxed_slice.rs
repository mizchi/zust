trait Parse: Sized {
    type Input;
    fn parse(value: Self::Input) -> Result<Self, &'static str>;
    fn many(values: Vec<u32>) -> Result<Box<[Self]>, &'static str>;
}
struct Item(u32);
impl Parse for Item {
    type Input = u32;
    fn parse(value: u32) -> Result<Self, &'static str> {
        Ok(Item(value))
    }
    fn many(values: Vec<u32>) -> Result<Box<[Self]>, &'static str> {
        values
            .into_iter()
            .map(|value| {
                if value == 0 {
                    Err("zero")
                } else {
                    <Self as Parse>::parse(value)
                }
            })
            .collect()
    }
}
fn main() {
    println!("{}", Item::many(vec![1, 2]).unwrap()[1].0);
    println!("{}", Item::many(vec![0]).is_err());
}
