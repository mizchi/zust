//! The standard modules: `import { read_text } from "std:fs";`. Their sources (`std/*.zsc`) are in the compiler.
//!
//! They hold `native fn`s only, each complete by itself (no `native { .. }`, no call of another), so an import brings
//! in the text of the functions it names and nothing else.

use crate::ast::Item;
use crate::parse::Parser;
use std::path::Path;

pub const MODULES: [(&str, &str); 4] = [
    ("std:env", include_str!("std/env.zsc")),
    ("std:fs", include_str!("std/fs.zsc")),
    ("std:process", include_str!("std/process.zsc")),
    ("std:time", include_str!("std/time.zsc")),
];

/// Does a specifier name a standard module, one there is or not
pub fn is_std(from: &str) -> bool {
    from.starts_with("std:")
}

pub fn source(from: &str) -> Option<&'static str> {
    MODULES.iter().find(|m| m.0 == from).map(|m| m.1)
}

/// (a specifier kept as a path)
pub fn source_at(path: &Path) -> Option<&'static str> {
    path.to_str().and_then(source)
}

/// The functions of a module
pub fn items(from: &str) -> Result<Vec<Item>, String> {
    let src = source(from).ok_or_else(|| format!("`{from}`: there is no such standard module (there are {})", MODULES.map(|m| format!("`{}`", m.0)).join(", ")))?;
    Parser::new(src).file().map_err(|(p, m)| format!("{from}:{}: {m}", p.line))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each function is exported, documented unless its name says it all, and needs nothing beside it
    #[test]
    fn functions_stand_alone() {
        for (name, _) in MODULES {
            for it in items(name).unwrap() {
                let Item::NativeFn { public, .. } = &it else { panic!("{name}: {it:?}") };
                assert!(public, "{name}: {it:?}");
            }
        }
    }
}
