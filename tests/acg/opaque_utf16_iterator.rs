use std::char::DecodeUtf16Error;

struct Text<'a>(&'a [u16]);

impl Text<'_> {
    fn chars(&self) -> impl Iterator<Item = char> + '_ {
        char::decode_utf16(self.0.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
    }
}

fn decode(data: &[u16]) -> impl Iterator<Item = Result<char, DecodeUtf16Error>> + '_ {
    char::decode_utf16(data.iter().copied())
}

fn main() {
    let data = [97u16, 0xD800, 98, 0xD83D, 0xDE00];
    let text = Text(&data);
    println!("{:?}", text.chars().collect::<Vec<_>>());
    println!("{}", decode(&data).filter(|item| item.is_err()).count());
}
