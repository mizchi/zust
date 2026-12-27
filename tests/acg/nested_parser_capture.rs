trait Parser {
    type Output;
    fn parse2(self, input: u32) -> Result<Self::Output, ()>;
}
impl<F, O> Parser for F
where
    F: FnOnce(u32) -> Result<O, ()>,
{
    type Output = O;
    fn parse2(self, input: u32) -> Result<O, ()> {
        self(input)
    }
}
fn parser(mut logical: impl FnMut(u32) -> Result<(), ()>) -> impl Parser<Output = ()> {
    move |arg| logical(arg)
}
fn process() -> Result<Vec<u32>, ()> {
    let mut targets: Option<Vec<u32>> = None;
    let p = parser(|meta| {
        if targets.is_some() {
            return Err(());
        }
        targets = Some(vec![meta]);
        Ok(())
    });
    p.parse2(3)?;
    let targets = if let Some(targets) = targets {
        targets
    } else {
        return Err(());
    };
    Ok(targets)
}
fn main() {
    println!("{:?}", process().unwrap());
}
