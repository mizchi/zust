use std::sync::Arc;

struct Custom {
    func: Arc<dyn Fn(&u32) -> Option<Result<u32, ()>> + Send + Sync + 'static>,
}
impl Custom {
    fn call(&self) -> Option<u32> {
        let value = format!("{}", "12").parse().expect("valid");
        (self.func)(&value).and_then(|result| result.ok())
    }
}
fn main() {
    let x = Custom { func: Arc::new(|n| Some(Ok(*n + 1))) };
    assert_eq!(x.call(), Some(13));
}
