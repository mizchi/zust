//! `#![deny(unused_imports)]` of an import of std's io traits (`use std::io::BufRead;`) that nothing uses: no method
//! of the trait is named anywhere, nor the trait itself (a bound, `dyn Write`, `BufRead::lines(r)`). A method of the
//! same name on another type (`Stdin::lines`, `Iterator::take`) counts as a use, so an import this keeps is one rustc
//! may still find unused, never the other way round

/// Each trait's methods, its provided ones too (`write!` / `writeln!` call `Write::write_fmt`)
const IO_TRAITS: &[(&str, &[&str])] = &[
    ("BufRead", &["fill_buf", "consume", "has_data_left", "read_until", "skip_until", "read_line", "split", "lines"]),
    ("Read", &[
        "read", "read_vectored", "is_read_vectored", "read_to_end", "read_to_string", "read_exact", "read_buf",
        "read_buf_exact", "by_ref", "bytes", "chain", "take",
    ]),
    ("Write", &[
        "write", "writeln", "write_vectored", "is_write_vectored", "flush", "write_all", "write_all_vectored", "write_fmt",
        "by_ref",
    ]),
    ("Seek", &["seek", "rewind", "stream_len", "stream_position", "seek_relative"]),
];

/// Whether the import of `path` (`std::io::BufRead`, `std::io::prelude::Read`), brought in as `name`, is one of std's io
/// traits that nothing `mentioned` names
pub(super) fn io_trait_unused(path: &str, name: &str, mentioned: impl Fn(&str) -> bool) -> bool {
    let path: String = path.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(last) = path.strip_prefix("std::io::").or_else(|| path.strip_prefix("::std::io::")) else { return false };
    let last = last.strip_prefix("prelude::").unwrap_or(last);
    let Some((_, methods)) = IO_TRAITS.iter().find(|(t, _)| *t == last) else { return false };
    !mentioned(name) && !methods.iter().any(|m| mentioned(m))
}

#[cfg(test)]
mod tests {
    use super::io_trait_unused;

    #[test]
    fn io_traits() {
        let words = |w: &'static [&'static str]| move |x: &str| w.contains(&x);
        assert!(io_trait_unused("std::io::BufRead", "BufRead", words(&["a", "main"])));
        assert!(io_trait_unused("std::io::prelude::Write", "W", words(&["println"])));
        // (a method of the trait named, or the trait: used)
        assert!(!io_trait_unused("std::io::BufRead", "BufRead", words(&["lines"])));
        assert!(!io_trait_unused("std::io::Write", "Write", words(&["writeln"])));
        assert!(!io_trait_unused("std::io::Read", "Read", words(&["Read"])));
        assert!(!io_trait_unused("std::io::Read", "R", words(&["R"])));
        // (not std's io traits)
        assert!(!io_trait_unused("std::fmt::Write", "Write", words(&[])));
        assert!(!io_trait_unused("io::Write", "Write", words(&[])));
    }
}
