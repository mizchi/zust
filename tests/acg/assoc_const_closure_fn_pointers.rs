// Captureless closures as fn pointers in an inherent impl's associated constants (ccusage's
// `ReadPolicy::PLAIN`): read directly, through struct update syntax, with `Self` in a closure, in a generic impl
// and in two impls of one type for different arguments, also with one initializer whose `Self` differs
use std::io;

#[derive(Clone, Copy)]
struct Policy {
    capacity: usize,
    retry: Option<fn(&str) -> String>,
    keep_tail: fn(io::ErrorKind) -> bool,
    interrupted: fn(Failure) -> Interruption,
    stage: bool,
}

struct Failure {
    error: io::Error,
}

enum Interruption {
    Reject(String),
}

impl Interruption {
    fn reason(self) -> String {
        match self {
            Interruption::Reject(reason) => reason,
        }
    }
}

impl Policy {
    const PLAIN: Self = Self {
        capacity: 8,
        retry: None,
        keep_tail: |_| false,
        interrupted: |failure| Interruption::Reject(failure.error.to_string()),
        stage: false,
    };
    const RETRY: Self = Self { retry: Some(|path| format!("{path}.bak")), keep_tail: |kind| kind == io::ErrorKind::UnexpectedEof, ..Self::PLAIN };
}

fn read(policy: Policy, path: &str) -> String {
    let retried = policy.retry.map(|retry| retry(path));
    let failure = Failure { error: io::Error::new(io::ErrorKind::Other, "torn") };
    format!(
        "{} {:?} {} {} {}",
        policy.capacity,
        retried,
        (policy.keep_tail)(io::ErrorKind::UnexpectedEof),
        (policy.interrupted)(failure).reason(),
        policy.stage
    )
}

fn read_file(path: &str, mut fold: impl FnMut(&str)) -> String {
    fold(path);
    read(Policy { stage: true, ..Policy::PLAIN }, path)
}

struct Made(u8);

impl Made {
    const MAKE: fn() -> Self = || Self(7);
    const NAMED: fn(u8) -> Made = |n| Made(n + 1);
}

struct Wrap<T>(T);

impl<T> Wrap<T> {
    const STEP: fn(u32) -> u32 = |x| x + 1;
}

impl Wrap<u8> {
    const SCALE: fn(u8) -> u8 = |x| x * 2;
    const SIZE: fn() -> usize = || std::mem::size_of::<Self>();
}

impl Wrap<u16> {
    const SCALE: fn(u16) -> u16 = |x| x * 3;
    const SIZE: fn() -> usize = || std::mem::size_of::<Self>();
}

fn main() {
    println!("{}", read(Policy::PLAIN, "a.jsonl"));
    println!("{}", read(Policy::RETRY, "b.jsonl"));
    let mut seen = Vec::new();
    println!("{}", read_file("c.jsonl", |path| seen.push(path.to_string())));
    println!("{seen:?}");
    println!("{} {}", Made::MAKE().0, Made::NAMED(2).0);
    println!("{} {}", Wrap::<i8>::STEP(1), Wrap::<String>::STEP(2));
    println!("{} {}", Wrap::<u8>::SCALE(5), Wrap::<u16>::SCALE(5));
    println!("{} {}", Wrap::<u8>::SIZE(), Wrap::<u16>::SIZE());
}
