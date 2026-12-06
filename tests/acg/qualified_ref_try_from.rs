struct Trie<T>(T);
type Alias = Trie<u16>;

fn reuse(input: &Alias) -> &Alias {
    < &Alias >::try_from(input).unwrap()
}

struct Status(u16);
struct Error;

impl From<std::convert::Infallible> for Error {
    fn from(error: std::convert::Infallible) -> Self { match error {} }
}

fn status<T>(value: T) -> Result<Status, Error>
where
    T: TryInto<Status>,
    <T as TryInto<Status>>::Error: Into<Error>,
{
    value.try_into().map_err(Into::into)
}

fn main() {
    let value = Trie(31u16);
    let same = reuse(&value);
    println!("{} {}", same.0, std::ptr::eq(same, &value));
    println!("{}", status(Status(204)).ok().unwrap().0);
}
