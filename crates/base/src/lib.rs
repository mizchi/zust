//! Small building blocks used throughout zustc (no external crates; zustc itself can compile them).
//! - fxhash: FxHasher / FxMap / FxSet for name tables etc.
//! - key: cache keys (Key / KeyHasher)
//! - prof: per-stage timing
//! - fsw: writing cache files over the last build's (without ext4's wait on a rewritten file)

pub mod fsw;
pub mod fxhash;
pub mod key;
pub mod cache_codec;
pub mod prof;
