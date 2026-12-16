wit_bindgen::generate!({
    inline: r"
        package survey:guest;
        interface counters {
            resource counter {
                constructor(start: u32);
                add: func(amount: u32) -> u32;
            }
            drops: func() -> u32;
        }
        world guest {
            export counters;
            import measure: func(value: string) -> u32;
            import transform: func(value: string) -> string;
            export string-length: func(value: string) -> u32;
            export host-string-length: func() -> u32;
            export echo: func(value: string) -> string;
            export host-echo: func(value: string) -> string;
            export list-copy: func(value: list<u32>) -> list<u32>;
            export fields: func(value: tuple<u32, string>) -> tuple<u32, string>;
        }
    ",
});

use exports::survey::guest::counters::{Guest as Counters, GuestCounter};
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering};

struct Component;
struct Counter(Cell<u32>);

static DROPPED: AtomicU32 = AtomicU32::new(0);

impl Counters for Component {
    type Counter = Counter;

    fn drops() -> u32 {
        DROPPED.load(Ordering::Relaxed)
    }
}

impl GuestCounter for Counter {
    fn new(start: u32) -> Self {
        Self(Cell::new(start))
    }

    fn add(&self, amount: u32) -> u32 {
        let sum = self.0.get() + amount;
        self.0.set(sum);
        sum
    }
}

impl Drop for Counter {
    fn drop(&mut self) {
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

impl Guest for Component {
    fn string_length(value: String) -> u32 {
        value.len() as u32
    }

    fn host_string_length() -> u32 {
        measure("héllö")
    }

    fn echo(value: String) -> String {
        value
    }

    fn host_echo(value: String) -> String {
        transform(&value)
    }

    fn list_copy(value: Vec<u32>) -> Vec<u32> {
        value
    }

    fn fields(value: (u32, String)) -> (u32, String) {
        value
    }
}

export!(Component);
