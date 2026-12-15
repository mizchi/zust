// `cfg_select!` arms that are expressions without braces (gpui_platform 0.3's `current_platform`): `pred => expr,`
// as a function's tail, in a `let`, as an operand (one expression: `2 * (1 + 2)`), and beside a `{ .. }` arm
fn platform(headless: bool) -> String {
    cfg_select! {
        target_os = "macos" => String::from("mac"),
        all(any(target_os = "linux", target_os = "freebsd"), not(target_env = "ohos")) => format!("linux {headless}"),
        target_family = "wasm" => {
            let _ = headless;
            String::from("web")
        },
        _ => String::from("other"),
    }
}
fn main() {
    println!("{}", platform(true));
    let a = cfg_select! { unix => 1 + 2, _ => 0 };
    let b = 2 * cfg_select! { windows => 5, _ => 1 + 2 };
    let c = cfg_select! { unix => [a, b].len() };
    let d: Vec<i32> = cfg_select! { windows => Vec::new(), _ => vec![a, b] };
    println!("{a} {b} {c} {d:?}");
}
