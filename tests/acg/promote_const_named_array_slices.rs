#[derive(Clone, Copy)]
struct Entry {
    value: u16,
    weight: u16,
}

impl Entry {
    const fn new(value: u16, weight: u16) -> Self {
        Self { value, weight }
    }
}

mod tables {
    use super::Entry;

    const fn entry(value: u16, weight: u16) -> Entry {
        Entry::new(value, weight)
    }

    pub const ENTRIES: [Entry; 2] = [entry(9, 6), entry(4, 7)];
}

static STATIC_ENTRIES: [Entry; 1] = [Entry { value: 13, weight: 11 }];

struct Descriptor {
    entries: &'static [Entry],
    order: &'static [u8],
    count: usize,
}

impl Descriptor {
    const ORDER: [u8; 4] = [3, 1, 4, 2];
    const READY: Self = Self { entries: &self::tables::ENTRIES, order: &Self::ORDER, count: 286 };
    const STATIC: Self = Self { entries: &STATIC_ENTRIES, order: &Self::ORDER, count: 1 };
}

static STATIC_DESCRIPTOR: &Descriptor = &Descriptor::STATIC;

fn descriptor() -> &'static Descriptor {
    &Descriptor::READY
}

fn use_stack() -> usize {
    let mut values = [41usize; 300];
    values[1] = 12;
    values[1] + values[2]
}

fn main() {
    let desc = descriptor();
    println!("{} {} {} {} {} {}", use_stack(), desc.count, desc.entries.len(), desc.entries[0].value, desc.entries[1].weight, desc.order[0]);
    println!("{} {} {} {}", STATIC_DESCRIPTOR.count, STATIC_DESCRIPTOR.entries.len(), STATIC_DESCRIPTOR.entries[0].value, STATIC_DESCRIPTOR.order.len());
}
