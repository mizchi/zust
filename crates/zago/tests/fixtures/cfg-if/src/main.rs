// cfg-if: a macro that picks among if / else if / else cfgs
cfg_if::cfg_if! {
    if #[cfg(target_os = "windows")] {
        fn os() -> &'static str { "windows" }
    } else if #[cfg(all(unix, target_pointer_width = "64"))] {
        fn os() -> &'static str { "unix64" }
    } else {
        fn os() -> &'static str { "other" }
    }
}

cfg_if::cfg_if! {
    if #[cfg(debug_assertions)] {
        fn mode() -> u32 { 1 }
    } else {
        fn mode() -> u32 { 2 }
    }
}

fn selected_words(words: [u64; 2]) -> [u64; 2] {
    cfg_if::cfg_if! {
        if #[cfg(all())] {
            let mut copy = [0; 2];
            copy[0] = words[1];
            copy[1] = words[0];
            copy
        } else if #[cfg(any())] {
            [0, 0]
        } else {
            words
        }
    }
}

fn main() {
    assert_eq!(selected_words([1, 2]), [2, 1]);
    println!("{}", os());
    let mut s = 0u64;
    for i in 0..50_000_000u64 {
        s = s.wrapping_add(i * mode() as u64 % 7);
    }
    println!("{}", s > 0);
    println!("done");
}
