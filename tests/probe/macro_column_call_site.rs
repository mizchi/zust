macro_rules! builtin_column {
    () => { column!() };
}
macro_rules! nested_column {
    () => { (|| builtin_column!())() };
}

fn main() {
    assert_eq!(builtin_column!(), 16);
    assert_eq!(nested_column!(), 16);
    assert_eq!(stringify!(column!()), "column!()");
}
