use darling::FromMeta;

#[derive(darling_macro::FromMeta)]
struct Options {
    enabled: darling::util::Flag,
}

fn main() {
    let options: syn::Meta = syn::parse_quote!(options(enabled));
    let options = Options::from_meta(&options).unwrap();
    assert!(options.enabled.is_present());
}
