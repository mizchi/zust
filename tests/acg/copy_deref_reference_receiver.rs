use std::mem::ManuallyDrop;

trait Unlock {
    fn unlock(&self, token: String);
}

struct MappedGuard<'a, R: Unlock> {
    raw: &'a R,
    guard: ManuallyDrop<String>,
}

impl<R: Unlock> MappedGuard<'_, R> {
    fn unlock(s: Self) {
        let mut s = ManuallyDrop::new(s);
        unsafe { s.raw.unlock(ManuallyDrop::take(&mut s.guard)) }
    }
}

struct Lock;
impl Unlock for Lock {
    fn unlock(&self, token: String) {
        assert_eq!(token, "token");
    }
}

fn main() {
    let guard = MappedGuard { raw: &Lock, guard: ManuallyDrop::new(String::from("token")) };
    MappedGuard::unlock(guard);
}
