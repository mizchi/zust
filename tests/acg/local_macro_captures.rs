fn main() {
    let tag = 7;
    macro_rules! bind {
        ($key:pat, $value:expr) => {
            let $key = 11;
            assert_eq!(tag, 7);
            assert_eq!($value, 11);
        };
    }
    bind!(tag, tag);
    macro_rules! pair {
        ($before:ident, $after:ident, $caller:expr) => {
            macro_rules! $before { () => { (tag, $caller) } }
            let tag = 13;
            macro_rules! $after { () => { (tag, $caller) } }
        }
    }
    macro_rules! same { () => { tag } }
    assert_eq!(same!(), 11);
    let tag = tag + 1;
    pair!(early, late, tag);
    let tag = 99;
    assert_eq!(early!(), (11, 12));
    assert_eq!(late!(), (13, 12));
    macro_rules! generated {
        ($value:expr) => {
            let local = $value;
            macro_rules! get_local { () => { local } }
            let local = 0;
            assert_eq!(get_local!(), $value);
            assert_eq!(local, 0);
        };
    }
    generated!(23);
    generated!(42);
    println!("{}", tag);
}
