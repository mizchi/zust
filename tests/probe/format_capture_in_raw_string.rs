// A format string's inline capture of a constant that the module collision rename renames, in a raw string as in a
// plain one: `format!(r#"<meta name="{ASSET_ROOT_ENV}">"#)` (dioxus-cli-config 0.7.10, #2295)
mod a {
    pub const ASSET_ROOT_ENV: &str = "DIOXUS_ASSET_ROOT";
    pub const N: u8 = 7;
    pub fn meta(base_path: &str) -> String {
        format!(r#"<meta name="{ASSET_ROOT_ENV}" content="{base_path}">"#,) + &format!(r"{N:>3}") + &format!("{N}")
    }
    pub fn braces() -> String { format!(r##"{{ASSET_ROOT_ENV}} "#{ASSET_ROOT_ENV}"#"##) }
}
mod b {
    pub const ASSET_ROOT_ENV: &str = "other";
    pub const N: u8 = 9;
}
fn main() {
    println!("{}", a::meta("/app"));
    println!("{} {} {}", a::braces(), b::ASSET_ROOT_ENV, b::N);
}
