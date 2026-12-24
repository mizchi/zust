//! The output passes that can refuse a checked file: its JS, its `@simd` kernels and the Rust of its `@wasm fn`s. The
//! compiler writes what they give; an editor wants their errors only.

use crate::analysis::{Diag, sorted};
use crate::ast::Item;
use crate::check::Info;
use crate::wasm::WFn;
use crate::{js, lower, simd, srcmap};

pub struct Options<'a> {
    pub jsx_runtime: &'a str,
    pub shared_runtime: bool,
    pub all_js: bool,
    pub no_simd: bool,
    /// the body has marks in it: see [`crate::srcmap`]
    pub marks: bool,
}

pub struct Output<'a> {
    pub js: js::Js<'a>,
    pub body: String,
    pub simd: Option<simd::Simd>,
    /// the `@wasm fn`s in Rust, and the Rust items they need
    pub lowered: Vec<WFn>,
    pub raw: String,
}

/// `items`, `info`: a file without errors, after [`crate::ast::desugar_methods`]
pub fn module<'a>(items: &[Item], info: &'a Info, o: &Options) -> Result<Output<'a>, Vec<Diag>> {
    let mut j = js::Js::new(info, o.jsx_runtime);
    j.shared_runtime = o.shared_runtime;
    if o.marks {
        j.marks = srcmap::Marks::new(&(items, o.jsx_runtime));
    }
    if !o.all_js {
        j.wasm_fns = items
            .iter()
            .filter_map(|it| match it {
                Item::Fn { name, wasm, simd, .. } if *wasm || *simd => Some(name.clone()),
                _ => None,
            })
            .collect();
    }
    let body = j.items(items);
    if !j.errors.is_empty() {
        return Err(sorted(j.errors));
    }
    // `@wasm fn`s and their transitive ordinary helpers are lowered to Rust.
    // `@simd fn`s: vectorized kernels (with --no-simd they go through zustc as @wasm ones)
    let is_simd = |n: &str| items.iter().any(|it| matches!(it, Item::Fn { name, simd: true, .. } if name == n));
    let (simd_wanted, wasm_wanted): (Vec<_>, Vec<_>) = j.wasm_wanted.iter().cloned().partition(|(n, _)| is_simd(n) && !o.no_simd);
    let simd_names: Vec<String> = simd_wanted.into_iter().map(|(n, _)| n).collect();
    let simd = simd::generate(items, info, &simd_names).map_err(sorted)?;
    let (mut lowered, raw) = lower::lower(items, info, &wasm_wanted, lower::Target::Wasm { scalar_simd: o.no_simd }).map_err(sorted)?;
    // (exported through a function that converts its `Option`s: see `Js::boundary`)
    for f in &mut lowered {
        f.public &= !items.iter().any(|it| matches!(it, Item::Fn { name, bounds, .. } if it.boundary().is_some() && (*name == f.js || !bounds.is_empty() && f.js.strip_prefix(name.as_str()).is_some_and(|r| r.starts_with('$')))));
    }
    Ok(Output { js: j, body, simd, lowered, raw })
}
