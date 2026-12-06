#![deny(rust_2024_compatibility)]

trait LocalPoll {
    fn poll(&self, _ctx: &mut core::task::Context<'_>) {}
}
impl<T> LocalPoll for T {}

fn unrelated() { use std::future::Future as _; }

#[allow(rust_2024_prelude_collisions)]
fn allowed() { core::pin::pin!(async {}).poll(&mut context()); }

fn run<T: LocalPoll>(p: T) { p.poll(&mut context()); }

fn main() {
    allowed();
    run(core::pin::pin!(async {}));
    core::pin::pin!(async {}).poll(&mut context());
}

fn context() -> core::task::Context<'static> { loop {} }
