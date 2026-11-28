// proc_macro outside a procedural macro, in a lib and its unit tests: an empty TokenStream needs no server
extern crate proc_macro;

use proc_macro::TokenStream;

/// The tokens of an empty stream
pub fn empty_len() -> usize {
    TokenStream::new().into_iter().count()
}

#[cfg(test)]
mod tests {
    use proc_macro::TokenStream;

    #[test]
    fn empty_stream() {
        let ts = TokenStream::new();
        assert!(ts.is_empty() && TokenStream::default().is_empty());
        assert_eq!(format!("{}|{:?}", ts, ts), "|TokenStream []");
        assert_eq!(super::empty_len(), 0);
        let all = TokenStream::from_iter(vec![TokenStream::new(), TokenStream::new()]);
        let mut more = all.clone();
        more.extend(vec![TokenStream::new()]);
        assert!(more.is_empty());
        assert_eq!(more.into_iter().size_hint(), (0, Some(0)));
    }

    #[test]
    fn not_available() {
        assert!(!proc_macro::is_available());
    }
}
