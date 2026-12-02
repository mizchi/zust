// A program's own type named String is no std String: it is not AsRef<Path> (E0277)
struct String;
fn f<T: AsRef<std::path::Path>>(_: T) {}
fn main() {
    f(String);
}
