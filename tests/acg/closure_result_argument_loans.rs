struct Path<'a> {
    low: &'a u8,
    flag: u8,
}

impl<'a> Path<'a> {
    fn limit(&self) -> &'a u8 {
        self.low
    }
}

fn choose<'a>(values: &'a [u8], mut f: impl FnMut(&'a u8) -> Result<&'a u8, u8>) -> Result<&'a u8, u8> {
    for value in values {
        if let Ok(value) = f(value) {
            return Ok(value);
        }
    }
    Err(1)
}

fn verify<'a>(path: &mut Path<'a>, values: &'a [u8], test: &dyn Fn(&u8) -> bool) -> Result<&'a u8, u8> {
    let result = choose(values, |value| {
        if value < path.limit() {
            return Err(2);
        }
        let flag = &path.flag;
        if test(flag) {
            return Ok(value);
        }
        Err(3)
    });
    result
}

fn main() {
    let low = 4;
    let mut path = Path { low: &low, flag: 5 };
    let values = [2u8, 7, 9];
    println!("{:?}", verify(&mut path, &values, &|flag| *flag > 4));
    println!("{:?}", verify(&mut path, &values, &|flag| *flag > 9));
}
