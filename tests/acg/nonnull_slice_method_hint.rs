use std::ptr::NonNull;
trait Alloc {
    unsafe fn grow(
        &self,
        ptr: NonNull<u8>,
        old: std::alloc::Layout,
        new: usize,
    ) -> Result<NonNull<[u8]>, ()>;
    unsafe fn grow_zeroed(
        &self,
        ptr: NonNull<u8>,
        old: std::alloc::Layout,
        new: usize,
    ) -> Result<NonNull<[u8]>, ()>;
}
struct Buffer<const MIN: usize>;
impl<const N: usize> Buffer<N> {
    #[allow(dead_code)]
    fn grow(
        &self,
        _ptr: NonNull<u8>,
        _old: std::alloc::Layout,
        _new: usize,
    ) -> Result<NonNull<u8>, ()> {
        Err(())
    }
}
impl<const MIN: usize> Alloc for &Buffer<MIN> {
    unsafe fn grow(
        &self,
        ptr: NonNull<u8>,
        _old: std::alloc::Layout,
        new: usize,
    ) -> Result<NonNull<[u8]>, ()> {
        Ok(NonNull::slice_from_raw_parts(ptr, new))
    }
    unsafe fn grow_zeroed(
        &self,
        ptr: NonNull<u8>,
        old: std::alloc::Layout,
        new: usize,
    ) -> Result<NonNull<[u8]>, ()> {
        let mut ptr = unsafe { self.grow(ptr, old, new)? };
        unsafe {
            ptr.as_mut()[old.size()..].fill(0);
        }
        Ok(ptr)
    }
}
fn main() {
    let mut ptr = [1u8, 2, 3, 4];
    unsafe {
        (&Buffer::<1>)
            .grow_zeroed(
                NonNull::new_unchecked(ptr.as_mut_ptr()),
                std::alloc::Layout::new::<u16>(),
                4,
            )
            .unwrap();
    }
    println!("{:?}", ptr);
}
