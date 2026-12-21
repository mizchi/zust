//! The target zustc compiles for: what `#[cfg(..)]` sees (`target_os`, `target_arch`, ...), and a number for cache
//! keys. x86-64 Linux (the default, an ELF object linked by the system's `cc`), AArch64 Linux (an ELF object from
//! the Cranelift backend, linked by a cross `cc`) and wasm32 (a module, no linker) are built today; a new target is a
//! variant here, its cfg values, and its backend and object writer.

/// A target zustc builds for
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Target {
    /// x86_64-unknown-linux-gnu (the default)
    X86_64Linux,
    /// aarch64-unknown-linux-gnu: the Cranelift backend only (minclif writes x86-64)
    Aarch64Linux,
    /// wasm32-unknown-unknown, with 32-bit values stored in linear memory.
    Wasm32,
}

impl Default for Target {
    fn default() -> Target {
        Target::X86_64Linux
    }
}

impl Target {
    /// Every target, for messages
    pub const ALL: [Target; 3] = [Target::X86_64Linux, Target::Aarch64Linux, Target::Wasm32];

    pub fn by_triple(triple: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|t| t.triple() == triple)
    }

    pub fn triple(self) -> &'static str {
        match self {
            Target::X86_64Linux => "x86_64-unknown-linux-gnu",
            Target::Aarch64Linux => "aarch64-unknown-linux-gnu",
            Target::Wasm32 => "wasm32-unknown-unknown",
        }
    }

    /// The triples zustc knows, for an error message: `a / b`
    pub fn known() -> String {
        Target::ALL.iter().map(|t| t.triple()).collect::<Vec<_>>().join(" / ")
    }

    pub fn is_wasm(self) -> bool {
        self == Target::Wasm32
    }

    pub fn pointer_size(self) -> u32 {
        if self.is_wasm() { 4 } else { 8 }
    }

    /// An AArch64 target: Cranelift's AArch64 backend and AArch64 relocations
    pub fn is_aarch64(self) -> bool {
        self == Target::Aarch64Linux
    }

    /// The target's part of a cache key: 0 for x86-64 Linux, so that its keys are what they were before targets
    pub fn id(self) -> u8 {
        match self {
            Target::X86_64Linux => 0,
            Target::Wasm32 => 1,
            Target::Aarch64Linux => 2,
        }
    }

    /// `#[cfg(name)]` for a name without a value that the target sets (`unix`)
    pub fn flag(self, name: &str) -> bool {
        match name {
            "unix" => self.family() == "unix",
            _ => false,
        }
    }

    /// `#[cfg(key = "val")]` for the keys the target sets
    pub fn kv(self, key: &str, val: &str) -> bool {
        match key {
            "target_os" => val == self.os(),
            "target_family" => val == self.family(),
            "target_arch" => val == self.arch(),
            "target_env" => val == self.env(),
            "target_vendor" => val == "unknown",
            "target_pointer_width" => val == if self.is_wasm() { "32" } else { "64" },
            "target_endian" => val == "little",
            "panic" => val == self.panic(),
            "target_has_atomic" => matches!(val, "8" | "16" | "32" | "64" | "ptr"),
            "target_feature" => self.features().contains(&val),
            _ => false,
        }
    }

    pub fn arch(self) -> &'static str {
        match self {
            Target::X86_64Linux => "x86_64",
            Target::Aarch64Linux => "aarch64",
            Target::Wasm32 => "wasm32",
        }
    }

    pub fn os(self) -> &'static str {
        match self {
            Target::X86_64Linux | Target::Aarch64Linux => "linux",
            Target::Wasm32 => "unknown",
        }
    }

    pub fn family(self) -> &'static str {
        match self {
            Target::X86_64Linux | Target::Aarch64Linux => "unix",
            Target::Wasm32 => "wasm",
        }
    }

    pub fn env(self) -> &'static str {
        match self {
            Target::X86_64Linux | Target::Aarch64Linux => "gnu",
            Target::Wasm32 => "",
        }
    }

    pub fn panic(self) -> &'static str {
        match self {
            Target::X86_64Linux | Target::Aarch64Linux => "unwind",
            Target::Wasm32 => "abort",
        }
    }

    pub fn features(self) -> &'static [&'static str] {
        match self {
            Target::X86_64Linux => &["sse", "sse2", "fxsr"],
            Target::Aarch64Linux => &["neon"],
            Target::Wasm32 => &["bulk-memory", "sign-ext", "nontrapping-fptoint", "multivalue", "simd128", "relaxed-simd"],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Target;

    #[test]
    fn triples_round_trip() {
        for t in Target::ALL {
            assert_eq!(Target::by_triple(t.triple()), Some(t));
        }
        assert_eq!(Target::by_triple("aarch64-apple-darwin"), None);
        assert_eq!(Target::default(), Target::X86_64Linux);
        assert_eq!(Target::X86_64Linux.id(), 0);
    }
}

#[path = "target_penc.rs"]
mod penc_impl;
