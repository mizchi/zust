// Exercise the subset used by the standalone compiler bundle.
include!("mini_pm2.rs");
mod memchr {
    include!("mini_memchr.rs");
}

#[test]
fn byte_searches_return_offsets_once_and_in_order() {
    let bytes = b"c-a-b-c";
    assert_eq!(memchr::memchr2(b'a', b'b', bytes), Some(2));
    assert_eq!(memchr::memchr3(b'a', b'b', b'c', bytes), Some(0));
    assert_eq!(memchr::memchr3(b'a', b'b', b'c', b""), None);
    assert_eq!(memchr::memchr3_iter(b'a', b'a', b'c', bytes).collect::<Vec<_>>(), [0, 2, 6]);
    let finder = memchr::memmem::Finder::new(b"-b");
    assert_eq!(finder.needle(), b"-b");
    assert_eq!(finder.find(bytes), Some(3));
}

#[test]
fn splitting_an_identifier_preserves_order_and_spans() {
    use proc_macro2::{Ident, Punct, Spacing, TokenStream, TokenTree};
    let tokens = TokenStream::from_str("  xyz").unwrap();
    let span = tokens.into_iter().next().unwrap().span();
    let mut hash = Punct::new('#', Spacing::Alone);
    hash.set_span(span);
    let mut out = TokenStream::new();
    out.extend([TokenTree::Ident(Ident::new("r", span)), TokenTree::Punct(hash)]);
    out.extend([TokenTree::Ident(Ident::new("xyz", span))]);
    let pieces = out.into_iter().map(|token| {
        assert_eq!(token.span().byte_range(), 2..5);
        token.to_string()
    }).collect::<Vec<_>>();
    assert_eq!(pieces, ["r", "#", "xyz"]);
}
