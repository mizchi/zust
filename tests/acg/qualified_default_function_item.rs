trait FromMeta: Sized {
    fn from_string(input: &str) -> Result<Self, &'static str>;

    fn from_nested_meta(input: &&str) -> Result<Self, &'static str> {
        Self::from_string(input)
    }

    fn value() -> u32 {
        7
    }
}

struct Number(u32);
struct Other;

impl FromMeta for Number {
    fn from_string(input: &str) -> Result<Self, &'static str> {
        input.parse::<u32>().map(Number).map_err(|_| "bad number")
    }
}

impl FromMeta for Other {
    fn from_string(_: &str) -> Result<Self, &'static str> {
        Ok(Other)
    }

    fn value() -> u32 {
        11
    }
}

fn parse(values: &[&str]) -> Result<Vec<Number>, &'static str> {
    values.iter().map(<Number as FromMeta>::from_nested_meta).collect()
}

fn invoke(callback: fn() -> u32) -> u32 {
    callback()
}

fn first<T>(a: T, _: T) -> T {
    a
}

fn main() {
    let values = parse(&["2", "40"]).unwrap();
    let invalid = parse(&["bad"]);
    println!("{} {:?}", values[0].0 + values[1].0, invalid.err());
    println!("{} {}", invoke(<Number as FromMeta>::value), invoke(<Other as FromMeta>::value));
    let callback = first(<Number as FromMeta>::value, <Number as FromMeta>::value);
    let explicit = first::<fn() -> u32>(<Number as FromMeta>::value, <Other as FromMeta>::value);
    let expected: fn() -> u32 = first(<Other as FromMeta>::value, <Number as FromMeta>::value);
    println!("{} {} {}", callback(), explicit(), expected());
}
