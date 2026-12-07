struct Path<'a>(&'a u8);

impl<'a> Path<'a> {
    fn head(&self) -> &'a u8 { self.0 }
}

fn choose<'a, F>(values: &'a [u8], mut check: F) -> Result<&'a u8, u8>
where
    F: FnMut(&'a u8) -> Result<&'a u8, u8>,
{
    for value in values {
        if let Ok(found) = check(value) {
            return Ok(found);
        }
    }
    Err(0)
}

fn verified<'a>(path: &Path<'a>, values: &'a [u8], check: Option<&dyn Fn(&u8) -> bool>) -> Result<&'a u8, u8> {
    let result = choose(values, |value| {
        if value < path.head() {
            return Err(1);
        }
        let verify = match check {
            Some(verify) => verify,
            None => return Ok(value),
        };
        if verify(value) { Ok(value) } else { Err(2) }
    });
    result
}

fn main() {
    let low = 4;
    let path = Path(&low);
    let values = [1, 4, 7, 10];
    println!("{:?}", verified(&path, &values, Some(&|v| *v % 2 == 1)));
    println!("{:?}", verified(&path, &values, None));
}
