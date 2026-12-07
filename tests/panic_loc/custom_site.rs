pub fn fail() -> ! {
    panic!("custom handler");
}

#[track_caller]
pub fn forward() -> ! {
    returning();
    fail_tracked()
}

#[track_caller]
fn returning() {}

#[track_caller]
fn fail_tracked() -> ! {
    panic!("tracked custom handler");
}
