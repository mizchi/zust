#[repr(C)]
struct Pair {
    left: u32,
    right: u32,
}

#[inline(never)]
extern "C" fn pair(left: u32, right: u32) -> Pair {
    Pair { left, right }
}

#[inline(never)]
fn keep(address: *const ()) -> *const () {
    address
}

fn main() {
    let inferred = keep(pair as _);
    let explicit = pair as *const ();
    assert_eq!(inferred, explicit);
    assert!(!explicit.is_null());
    assert_eq!(pair(17, 29).right, 29);
}
