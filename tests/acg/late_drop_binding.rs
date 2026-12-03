struct Guard(u32);

impl Drop for Guard {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn ready(early: bool) -> Result<(), ()> {
    if early { Err(()) } else { Ok(()) }
}

fn assign(early: bool, replace: bool) -> Result<(), ()> {
    let mut guard;
    ready(early)?;
    guard = Guard(1);
    if replace {
        guard = Guard(2);
    }
    println!("done {}", guard.0);
    Ok(())
}

fn conditional(init: bool) {
    let _guard: Guard;
    if init {
        _guard = Guard(3);
    }
    println!("conditional");
}

fn main() {
    let _ = assign(true, false);
    let _ = assign(false, false);
    let _ = assign(false, true);
    conditional(false);
    conditional(true);
}
