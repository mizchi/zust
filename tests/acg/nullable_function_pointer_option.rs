type Callback = extern "C" fn(u32) -> u32;

extern "C" fn increment(value: u32) -> u32 {
    value + 1
}

static PRESENT: Option<Callback> = Some(increment);
static ABSENT: Option<Callback> = None;

#[repr(C)]
struct NullableCallbacks {
    callback: Option<Callback>,
    context: *mut (),
}

#[repr(C)]
struct CallbackWithContext {
    callback: Callback,
    context: *mut (),
}

fn invoke(callback: Option<Callback>, value: u32) -> u32 {
    match callback {
        Some(function) => function(value),
        None => value,
    }
}

fn main() {
    println!("{} {}", size_of::<Option<Callback>>() == size_of::<Callback>(), align_of::<Option<Callback>>() == align_of::<Callback>());
    println!("{}", size_of::<NullableCallbacks>() == size_of::<CallbackWithContext>());
    println!("{} {}", invoke(PRESENT, 4), invoke(ABSENT, 4));
    println!("{}", std::mem::discriminant(&ABSENT) != std::mem::discriminant(&PRESENT));
    let mut local = Some(increment as Callback);
    let taken = local.take();
    println!("{} {}", invoke(taken, 7), local.is_none());
    let zero: usize = unsafe { std::mem::transmute(ABSENT) };
    let callback: Callback = unsafe { std::mem::transmute(PRESENT) };
    println!("{} {}", zero, callback(10));
}
