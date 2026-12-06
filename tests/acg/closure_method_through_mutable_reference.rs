struct Recv {
    total: u32,
}

impl Recv {
    fn bump(&mut self, amount: u32) {
        self.total += amount;
    }
}

struct Actions {
    recv: Recv,
    other: u32,
}

impl Actions {
    fn finish<T>(&mut self, _: &T, amount: u32) {
        self.other += amount;
    }
}

struct Counts(u32);

impl Counts {
    fn transition<F: FnOnce(&mut Counts, &mut u32)>(&mut self, callback: F) {
        callback(self, &mut 3);
    }
}

struct Engine {
    actions: Actions,
    counts: Counts,
}

impl Engine {
    fn recv_data<T>(&mut self, input: &T) {
        let actions = &mut self.actions;
        self.counts.transition(|counts, stream| {
            actions.recv.bump(*stream);
            actions.finish(input, counts.0);
        });
    }
}

fn main() {
    let mut engine = Engine {
        actions: Actions { recv: Recv { total: 0 }, other: 0 },
        counts: Counts(7),
    };
    engine.recv_data(&true);
    println!("{} {}", engine.actions.recv.total, engine.actions.other);
}
