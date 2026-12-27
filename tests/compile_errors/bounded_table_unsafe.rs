trait Config {}
impl Config for u8 {}
unsafe fn handle<C: Config>(_: C) {}
static TABLE: [fn(u8); 1] = [handle];
fn main() {
    TABLE[0](7);
}
