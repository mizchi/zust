use std::cell::RefCell;
use zust_core::session::{Options, Session};

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn input(n: usize) -> *mut u8 {
    INPUT.with(|p| {
        let mut data = p.borrow_mut();
        data.resize(n, 0);
        data.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn output() -> *const u8 {
    OUTPUT.with(|p| p.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn compile() -> i32 {
    let opts = Options {
        jobs: 1,
        no_cache: true,
        backend: Some(zust_wasm::compile),
        module_writer: Some(zust_wasm::write_module),
        edition: 2024,
        ..Options::default()
    };
    let mut session = Session::new(opts);
    let result = INPUT.with(|data| {
        let input = data.borrow();
        let src = std::str::from_utf8(&input).map_err(|e| e.to_string())?;
        session.build_module(src)
    });
    OUTPUT.with(|p| {
        let mut data = p.borrow_mut();
        match result {
            Ok(wasm) => {
                *data = wasm;
                data.len() as i32
            }
            Err(error) => {
                *data = error.into_bytes();
                -(data.len() as i32)
            }
        }
    })
}
