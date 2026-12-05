use std::sync::atomic::{AtomicUsize, Ordering};

#[repr(u8)]
enum Mode {
    Memory = 5,
    Network = 2,
    Disk = 9,
}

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
}
