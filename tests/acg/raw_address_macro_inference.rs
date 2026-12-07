use std::ptr;
use std::sync::Arc;

static mut REGISTRY: Option<Arc<u8>> = None;

fn set_registry() -> Result<&'static Arc<u8>, u8> {
    Err(8)
}

fn global_registry() -> &'static Arc<u8> {
    set_registry().or_else(|err| {
        let registry = unsafe { &*ptr::addr_of!(REGISTRY) };
        registry.as_ref().ok_or(err)
    }).expect("registry not initialized")
}

fn main() {
    let registry = core::ptr::addr_of_mut!(REGISTRY);
    unsafe { *registry = Some(Arc::new(42)); }
    println!("{}", **global_registry());
}
