fn main() {
    let signs = ['+', '-'];
    assert_eq!("--8".strip_prefix(signs), Some("-8"));
    assert_eq!("8++".strip_suffix(signs), Some("8+"));

    let multibyte = ['λ', '🦀'];
    assert_eq!("🦀λtext".strip_prefix(&multibyte), Some("λtext"));
    assert_eq!("text🦀λ".strip_suffix(&multibyte[..]), Some("text🦀"));
    assert_eq!("λ".strip_suffix(multibyte), Some(""));
    assert_eq!("".strip_prefix(multibyte), None);
    assert_eq!("plain".strip_suffix(multibyte), None);
    assert_eq!("plain".strip_prefix([]), None);
    assert_eq!("plain".strip_suffix(&[]), None);
    assert_eq!("--8".strip_prefix("--"), Some("8"));
}
