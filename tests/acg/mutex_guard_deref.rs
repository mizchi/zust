use std::ops::Deref;
use std::sync::MutexGuard;

fn read(guard: MutexGuard<'_, u32>) -> u32 {
    *guard.deref()
}

fn main() {}
