fn main() {
    assert_eq!(stringify!(Some), "Some");
    assert_eq!(core::stringify!(Option::Some), "Option::Some");
    assert_eq!(stringify! { (Some) }, "(Some)");
    assert_eq!(Some(41).map(Some), Some(Some(41)));
}
