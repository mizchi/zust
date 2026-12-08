struct Number(u32);
struct Predicate(u32);
struct Label;

type Parsed<T> = Result<T, &'static str>;

fn split() -> Parsed<Vec<u32>> {
    Ok(vec![42])
}

trait FromMeta: Sized {
    fn from_list(_: &[u32]) -> Parsed<Self> {
        Err("unsupported list")
    }

    fn from_word() -> Parsed<Self> {
        Err("unsupported")
    }

    fn from_meta(list: bool) -> Parsed<Self> {
        (match list {
            false => Self::from_word(),
            true => Self::from_list(&split()?[..]),
        })
        .map_err(|err| err)
    }
}

impl FromMeta for Vec<Number> {
    fn from_list(input: &[u32]) -> Parsed<Self> {
        Ok(vec![Number(input[0])])
    }
}

impl FromMeta for Vec<Predicate> {
    fn from_list(input: &[u32]) -> Parsed<Self> {
        Ok(vec![Predicate(input[0] + 1)])
    }
}

impl FromMeta for Vec<Label> {}

fn main() {
    let number = Vec::<Number>::from_meta(true).unwrap();
    let predicate = Vec::<Predicate>::from_meta(true).unwrap();
    println!("{} {}", number[0].0, predicate[0].0);
    println!("{:?}", Vec::<Label>::from_meta(true).err());
}
