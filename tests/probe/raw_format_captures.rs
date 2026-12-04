fn main() {
    let r#type = 7;
    assert_eq!(format!("{type}"), "7");
    assert_eq!(format!("{type}", r#type = 9), "9");

    let r#struct = 3;
    assert_eq!(format!("{type:struct$}"), "  7");
    let make = || format!("{type:struct$}");
    assert_eq!(make(), "  7");
    let make = || format!("{type:struct$}", r#struct = 4);
    assert_eq!(make(), "   7");

    let r#type = String::from("outer");
    let make = move || format!("{type}", r#type = "named");
    assert_eq!(make(), "named");
    assert_eq!(r#type, "outer");
}
