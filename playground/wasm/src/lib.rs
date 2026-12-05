use serde_json::json;
use std::cell::RefCell;
use zust_core::session::{Options, Session};
use zust_ide::navigate::{self, FileIndex};

mod std_completion;

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static PRELUDE_INDEX: FileIndex = FileIndex::library(zust_syntax::prelude::PRELUDE.to_owned(), vec![]);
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

fn session() -> Session {
    Session::new(Options {
        jobs: 1,
        no_cache: true,
        backend: Some(zust_wasm::compile),
        target: zust_syntax::target::Target::Wasm32,
        module_writer: Some(zust_wasm::write_module),
        edition: 2024,
        ..Options::default()
    })
}

fn respond(f: impl FnOnce(&str) -> Result<Vec<u8>, String>) -> i32 {
    let result = INPUT.with(|data| {
        let input = data.borrow();
        let src = std::str::from_utf8(&input).map_err(|e| e.to_string())?;
        f(src)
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

#[unsafe(no_mangle)]
pub extern "C" fn compile() -> i32 {
    respond(|src| session().build_module(src))
}

#[unsafe(no_mangle)]
pub extern "C" fn check() -> i32 {
    respond(|src| {
        let diagnostics: Vec<_> = session().check(src).into_iter().map(|d| {
            json!({ "line": d.line, "column": d.col, "message": d.msg })
        }).collect();
        serde_json::to_vec(&diagnostics).map_err(|e| e.to_string())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn complete(offset: usize) -> i32 {
    respond(|src| {
        if !src.is_char_boundary(offset) {
            return Err("Invalid completion offset".into());
        }
        let index = FileIndex::new(src.to_owned(), vec![]);
        let (items, incomplete) = PRELUDE_INDEX.with(|prelude| {
            std_completion::complete(&index, offset, prelude)
                .unwrap_or_else(|| navigate::complete(&[&index, prelude], 0, offset))
        });
        let items: Vec<_> = items.into_iter().map(|item| {
            let kind = if item.local {
                "Variable".into()
            } else if item.detail == "keyword" {
                "Keyword".into()
            } else {
                item.kind.map_or_else(|| "Text".into(), |kind| format!("{kind:?}"))
            };
            json!({ "label": item.label, "detail": item.detail, "kind": kind })
        }).collect();
        serde_json::to_vec(&json!({ "items": items, "incomplete": incomplete })).map_err(|e| e.to_string())
    })
}
