// A stand-in for unicode_ident in the self-host bundle (tests/selfhost/build_compiler.py): exact for ASCII; other characters
// by `char::is_alphabetic` / `is_alphanumeric`, which are close to XID_Start / XID_Continue but not the same.
pub fn is_xid_start(c: char) -> bool {
    c.is_ascii_alphabetic() || (!c.is_ascii() && c.is_alphabetic())
}
pub fn is_xid_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || (!c.is_ascii() && c.is_alphanumeric())
}
