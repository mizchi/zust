// `Option<&[u8]> == Some(&lang)` with `lang: [u8; 2]` (whoami's lang_str_eq): the right operand coerces to the left's
// type, so the left's `&[u8]` is not taken for a `&[u8; 2]`.
fn lang_eq(s: &str, lang: [u8; 2], country: Option<[u8; 2]>) -> bool {
    let mut iter = s.split(['_', '-']);
    let string_lang = iter.next().map(|s| s.as_bytes());
    let string_country = iter.next().map(|s| s.as_bytes());
    let Some(country) = country else {
        return string_lang == Some(&lang) && string_country.is_none();
    };
    string_lang == Some(&lang) && string_country == Some(&country)
}

fn main() {
    let l = Some("ab".as_bytes());
    println!("{} {}", l == Some(b"ab"), l != Some(&[b'a', b'c']));
    println!("{} {} {}", lang_eq("en_US", *b"en", Some(*b"US")), lang_eq("fr", *b"fr", None), lang_eq("en-GB", *b"en", Some(*b"US")));
}
