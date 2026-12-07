// A promoted `&Vtable { .. }` in a generic fn whose fields name generic fns and associated constants generic over
// the fn's type parameters (tokio's task vtable): the table is static data of each instance, its offsets evaluated
// with the parameters bound, so the reference outlives the call
use std::ptr::NonNull;

struct Vtable {
    poll: unsafe fn(NonNull<Header>) -> usize,
    trailer_offset: usize,
    core_offset: usize,
}
struct Header {
    state: usize,
    vtable: &'static Vtable,
}
struct Core<T> {
    value: T,
    id: u64,
}
struct Trailer {
    tag: u32,
}
#[repr(C)]
struct Cell<T> {
    header: Header,
    core: Core<T>,
    trailer: Trailer,
}

const fn offset_after(offset: usize, size: usize, align: usize) -> usize {
    let mut offset = offset;
    let misalign = offset % align;
    if misalign > 0 {
        offset += align - misalign;
    }
    offset + size
}

struct OffsetHelper<T>(T);
impl<T> OffsetHelper<T> {
    const CORE_OFFSET: usize = offset_after(std::mem::size_of::<Header>(), 0, std::mem::align_of::<Core<T>>());
    const TRAILER_OFFSET: usize = offset_after(
        offset_after(std::mem::size_of::<Header>(), std::mem::size_of::<Core<T>>(), std::mem::align_of::<Core<T>>()),
        0,
        std::mem::align_of::<Trailer>(),
    );
}

unsafe fn poll<T>(_h: NonNull<Header>) -> usize {
    std::mem::size_of::<T>()
}

fn vtable<T>() -> &'static Vtable {
    &Vtable { poll: poll::<T>, trailer_offset: OffsetHelper::<T>::TRAILER_OFFSET, core_offset: OffsetHelper::<T>::CORE_OFFSET }
}

fn clobber(n: u64) -> u64 {
    let a = [n; 64];
    a.iter().sum()
}

fn check<T>(value: T) {
    let cell = Box::new(Cell { header: Header { state: 1, vtable: vtable::<T>() }, core: Core { value, id: 7 }, trailer: Trailer { tag: 9 } });
    println!("{}", clobber(3));
    let h = NonNull::from(&cell.header);
    let vt = cell.header.vtable;
    let trailer = unsafe { &*h.as_ptr().cast::<u8>().add(vt.trailer_offset).cast::<Trailer>() };
    let core = unsafe { &*h.as_ptr().cast::<u8>().add(vt.core_offset).cast::<Core<T>>() };
    let at = |p: *const u8| p as usize - h.as_ptr() as usize;
    println!(
        "trailer {} {} core {} {} id {} size {} state {}",
        vt.trailer_offset == at(&cell.trailer as *const Trailer as *const u8),
        trailer.tag,
        vt.core_offset == at(&cell.core as *const Core<T> as *const u8),
        core.id,
        cell.core.id,
        unsafe { (vt.poll)(h) },
        cell.header.state,
    );
    let _ = &core.value;
}

fn main() {
    check(5u8);
    check([1u64; 5]);
    check((1u16, String::from("s")));
}
