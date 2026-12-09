// A method called on a std constant named by its whole path (cc's `std::env::consts::EXE_EXTENSION.is_empty()`),
// beside a program's own constant of the same name
const OS: &str = "mine";

fn main() {
    println!("{}", std::env::consts::EXE_EXTENSION.is_empty());
    println!("{} {}", std::env::consts::OS.len(), OS.len());
    println!("{}", std::env::consts::FAMILY.to_uppercase());
    println!("{}", std::path::MAIN_SEPARATOR_STR.starts_with('/'));
    println!("{}", std::path::MAIN_SEPARATOR.is_ascii());
    let ext = std::env::consts::DLL_EXTENSION;
    println!("{}", ext.len());
}
