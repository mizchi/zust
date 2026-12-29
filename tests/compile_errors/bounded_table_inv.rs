trait Config {}
struct Invalid;
fn handle<C: Config>(_: C) {}
static TABLE: [fn(Invalid); 1] = [handle];
fn main() {
    TABLE[0](Invalid);
}
