use std::any::Any;
use std::sync::Arc;
#[derive(Clone, Debug)]
struct V(String);
fn take<T: Any + Clone + Send + Sync>(a: Arc<dyn Any + Send + Sync>) -> Result<T, Arc<dyn Any + Send + Sync>> {
    let v = Arc::downcast::<T>(a)?;
    Ok(Arc::try_unwrap(v).unwrap_or_else(|arc| (*arc).clone()))
}
fn main() {
    let a: Arc<dyn Any + Send + Sync> = Arc::new(V("x".into()));
    let b = a.clone();
    println!("{:?}", take::<V>(a).map_err(|_| "no"));
    println!("{:?}", take::<u32>(b.clone()).is_err());
    println!("{:?}", b.downcast_ref::<V>());
    let c: Arc<dyn Any + Send + Sync> = Arc::new(7u64);
    println!("{:?}", take::<u64>(c).ok());
}
