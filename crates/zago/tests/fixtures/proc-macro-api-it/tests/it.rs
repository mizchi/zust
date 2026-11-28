// an integration test that is the only crate of its package to write `extern crate proc_macro;`
extern crate proc_macro;

#[test]
fn not_available_in_an_integration_test() {
    assert!(!proc_macro::is_available());
    assert!(proc_macro::TokenStream::new().is_empty());
    assert_eq!(pm_api_it::two(), 2);
}
