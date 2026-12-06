struct State {
    choices: [Option<&'static u32>; 2],
}
static VALUES: [u32; 2] = [12, 31];

impl State {
    fn read(&self, idx: usize) -> Option<&u32> {
        self.choices[idx]
    }

    fn returned(&self) -> (usize, &u32) {
        let idx = 1;
        let item = self.read(idx).unwrap_or_else(|| {
            if false && false {
                println!("{} {}", "probe.rs", format_args!("idx={}", idx));
            }
            unsafe { &*VALUES.as_ptr().add(idx) }
        });
        (idx, item)
    }
}

fn main() {
    let state = State { choices: [None, None] };
    println!("{:?}", state.returned());
}
