//! zust-analyzer: the LSP server (stdio). Editors launch `zust-analyzer`

// Use the same allocator as zago for indexing and repeated navigation.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[global_allocator]
static ALLOCATOR: zago::allocator::Allocator = zago::allocator::Allocator;

// The server indexes many files in short-lived jobs. Return unused
// pages promptly between jobs instead of keeping each thread's peak.
// The Rust bindings omit mi_option_purge_delay (15 in mimalloc v2).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn configure_allocator() {
    unsafe extern "C" {
        fn mi_version() -> std::ffi::c_int;
        fn mi_option_set(option: std::ffi::c_int, value: std::ffi::c_long);
    }
    const MI_OPTION_PURGE_DELAY: std::ffi::c_int = 15;
    if ["MIMALLOC_PURGE_DELAY", "MIMALLOC_RESET_DELAY", "mimalloc_purge_delay", "mimalloc_reset_delay"]
        .iter().any(|name| std::env::var_os(name).is_some())
    {
        return;
    }
    // SAFETY: the selected allocator supplies both C functions. Use
    // only its v2 option number, with a millisecond count.
    unsafe {
        if (20_000..30_000).contains(&mi_version()) {
            mi_option_set(MI_OPTION_PURGE_DELAY, 1);
        }
    }
}

fn main() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    configure_allocator();
    std::process::exit(match zust_analyzer::run(std::io::BufReader::new(std::io::stdin()), std::io::stdout().lock()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("zust-analyzer: {e}");
            1
        }
    });
}
