//! Prepare the builtin prelude with the same parser used by Session.
//! This table is part of the compiler. There are no user inputs.
use std::{collections::BTreeMap, env, fs, path::PathBuf};
use zust_syntax::{ast_summary, lexer, prelude::PRELUDE, types::Summary};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(zust_prelude_summaries)");
    let items = lexer::split(PRELUDE).expect("builtin prelude");
    let mut sums = Vec::with_capacity(items.len());
    let mut entries = BTreeMap::new();
    // Use exactly the modern closure capture mode. Other editions
    // continue parsing normally.
    zust_syntax::ast_closure::WILD_FAKE_READS.with(|c| c.set(true));
    for it in &items {
        let owner = ast_summary::owner_of(it, &sums);
        let Ok(sm) = ast_summary::parse_and_summarize(PRELUDE, it, owner.as_ref()) else {
            sums.push(Summary::default());
            continue;
        };
        let mut bytes = Vec::new();
        sm.encode(&mut bytes);
        let prev = entries.entry(it.hash).or_insert_with(|| bytes.clone());
        assert_eq!(*prev, bytes, "ambiguous builtin at {}", it.line);
        sums.push(sm);
    }
    // Store the full key and the length with each record. Slot zero
    // points outside the records and marks the end of a probe sequence.
    let n = (2 * entries.len()).next_power_of_two();
    let mut slots = vec![0u32; n];
    let mut table = vec![0; 4 + 4 * n];
    table[..4].copy_from_slice(&((n - 1) as u32).to_le_bytes());
    for (key, body) in entries {
        let mut slot = key as usize & (n - 1);
        while slots[slot] != 0 { slot = (slot + 1) & (n - 1); }
        slots[slot] = u32::try_from(table.len()).unwrap();
        table.extend_from_slice(&key.to_le_bytes());
        table.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
        table.extend_from_slice(&body);
    }
    for (word, slot) in table[4..].chunks_exact_mut(4).zip(slots) {
        word.copy_from_slice(&slot.to_le_bytes());
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("prelude.bin"), table).unwrap();
    println!("cargo:rustc-cfg=zust_prelude_summaries");
}
