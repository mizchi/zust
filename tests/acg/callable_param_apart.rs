// An FnOnce(Box<Core>, &Ctx) -> (Box<Core>, R) result does not hold the &Ctx argument (tokio's CoreGuard::enter, issue 1365).
use std::cell::RefCell;
struct Core(u8);
struct Ctx { core: RefCell<Option<Box<Core>>> }
enum SchedCtx { Cur(Ctx) }
impl SchedCtx { fn expect_current(&self) -> &Ctx { match self { SchedCtx::Cur(c) => c } } }
fn set_scheduler<R>(v: &SchedCtx, f: impl FnOnce() -> R) -> R { let _ = v; f() }
struct Guard { context: SchedCtx }
impl Guard {
    fn enter<F, R>(self, f: F) -> R
    where
        F: FnOnce(Box<Core>, &Ctx) -> (Box<Core>, R),
    {
        let context = self.context.expect_current();
        let core = context.core.borrow_mut().take().expect("core missing");
        let (core, ret) = set_scheduler(&self.context, || f(core, context));
        *context.core.borrow_mut() = Some(core);
        ret
    }
}
fn main() {
    let g = Guard { context: SchedCtx::Cur(Ctx { core: RefCell::new(Some(Box::new(Core(1)))) }) };
    let v: Option<Vec<&str>> = g.enter(|core, _c| (core, Some(vec!["x"])));
    println!("{:?}", v);
}
