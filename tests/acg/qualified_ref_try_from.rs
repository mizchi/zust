struct Trie<T>(T);
type Alias = Trie<u16>;

fn reuse(input: &Alias) -> &Alias {
    < &Alias >::try_from(input).unwrap()
}

struct Status(u16);
struct BuildError;
struct Parts(u16);

impl From<std::convert::Infallible> for BuildError {
    fn from(error: std::convert::Infallible) -> Self { match error {} }
}

impl TryFrom<Parts> for Status {
    type Error = BuildError;

    fn try_from(parts: Parts) -> Result<Self, BuildError> {
        if parts.0 == 0 { Err(BuildError) } else { Ok(Status(parts.0)) }
    }
}

fn status<T>(value: T) -> Result<Status, BuildError>
where
    T: TryInto<Status>,
    <T as TryInto<Status>>::Error: Into<BuildError>,
{
    value.try_into().map_err(Into::into)
}

fn decode<T: TryInto<Status>>(value: T) -> Result<Status, <T as TryInto<Status>>::Error> {
    value.try_into()
}

fn main() {
    let value = Trie(31u16);
    let same = reuse(&value);
    println!("{} {}", same.0, std::ptr::eq(same, &value));
    println!("{}", status(Status(204)).ok().unwrap().0);
    println!("{} {}", status(Parts(713)).ok().unwrap().0, decode(Parts(0)).is_err());
}
