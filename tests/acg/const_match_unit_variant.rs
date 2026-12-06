use std::sync::atomic::{AtomicUsize, Ordering};

#[repr(u8)]
enum Mode {
    Memory = 5,
    Network = 2,
    Disk = 9,
}

impl Mode {
    const DEFAULT: Self = Self::Memory;

    const fn limit(self) -> usize {
        match self {
            Self::Memory => 5,
            Self::Network => 2,
            Self::Disk => 9,
        }
    }

    const fn code(self) -> usize {
        self as usize
    }
}

struct Index([u8; Mode::DEFAULT.limit()]);
const LOOKUP: Index = Index([0; Mode::Memory.code()]);

struct Configuration(AtomicUsize);

impl Configuration {
    const fn new(mode: Mode) -> Self {
        Self(AtomicUsize::new(Self::limit(mode)))
    }

    const fn limit(mode: Mode) -> usize {
        match mode {
            Mode::Disk | Mode::Memory => 100,
            _ => 30,
        }
    }
}

static NETWORK: Configuration = Configuration::new(Mode::Network);
static DISK: Configuration = Configuration::new(Mode::Disk);
static MEMORY: usize = Configuration::limit(Mode::Memory);

fn main() {
    println!(
        "{} {} {}",
        NETWORK.0.load(Ordering::Relaxed),
        DISK.0.load(Ordering::Relaxed),
        MEMORY
    );
    println!("{} {}", LOOKUP.0.len(), Mode::Disk.limit());
}
