const fn allowed(flag: bool) -> bool {
    match flag {
        true => true,
        false => unsafe { std::hint::unreachable_unchecked() },
    }
}

const OK: bool = allowed(true);

fn main() {
    assert!(OK);
}
