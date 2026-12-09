// A closure that captures a local only to clone it (derived Clone, a type with no references) gives the call's
// result no borrow of it: the local can be moved while the result lives (tracing-subscriber's Layered::try_close)
#[derive(Clone, Debug)]
struct Id(u32);
struct Registry(u32);
struct CloseGuard<'a> { reg: &'a Registry, id: Id, closing: bool }
impl Registry {
    fn start_close(&self, id: Id) -> CloseGuard<'_> { CloseGuard { reg: self, id, closing: false } }
}
impl<'a> CloseGuard<'a> { fn set_closing(&mut self) { self.closing = true; } }
impl<'a> Drop for CloseGuard<'a> {
    fn drop(&mut self) { println!("drop {} {:?} {}", self.reg.0, self.id, self.closing); }
}
fn on_close(id: Id) { println!("close {:?}", id); }
fn close(reg: Option<&Registry>, id: Id) -> bool {
    let mut guard = reg.map(|registry| registry.start_close(id.clone()));
    if id.0 > 0 {
        if let Some(g) = guard.as_mut() { g.set_closing() };
        on_close(id);
        true
    } else {
        false
    }
}
fn main() {
    let r = Registry(7);
    println!("{}", close(Some(&r), Id(3)));
}
