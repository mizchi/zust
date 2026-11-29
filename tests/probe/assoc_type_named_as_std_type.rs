// An associated type named as the std type it is (parking_lot's `type Duration = Duration;` in its `RawMutexTimed`
// impls, #254): the trait's and the impl's `type Duration` define no type of the program, and `Duration` is still
// std's; an impl's projection through another impl's
mod lock_api {
    pub unsafe trait RawMutexTimed {
        type Duration;
        type Instant;
        fn try_lock_for(&self, timeout: Self::Duration) -> bool;
        fn now(&self) -> Self::Instant;
    }
}

mod raw_mutex {
    use std::time::{Duration, Instant};

    pub struct RawMutex(pub u64);

    unsafe impl crate::lock_api::RawMutexTimed for RawMutex {
        type Duration = Duration;
        type Instant = Instant;
        fn try_lock_for(&self, timeout: Duration) -> bool {
            timeout.as_secs() > self.0
        }
        fn now(&self) -> Instant {
            Instant::now()
        }
    }
}

mod raw_fair_mutex {
    use crate::raw_mutex::RawMutex;

    pub struct RawFairMutex(pub(crate) RawMutex);

    unsafe impl crate::lock_api::RawMutexTimed for RawFairMutex {
        type Duration = <RawMutex as crate::lock_api::RawMutexTimed>::Duration;
        type Instant = <RawMutex as crate::lock_api::RawMutexTimed>::Instant;
        fn try_lock_for(&self, timeout: Self::Duration) -> bool {
            self.0.try_lock_for(timeout)
        }
        fn now(&self) -> Self::Instant {
            self.0.now()
        }
    }
}

use lock_api::RawMutexTimed;
use std::time::Duration;

fn main() {
    let m = raw_fair_mutex::RawFairMutex(raw_mutex::RawMutex(2));
    println!("{}", m.try_lock_for(Duration::from_secs(5)));
    println!("{}", m.try_lock_for(Duration::from_millis(1500)));
    let t = m.now();
    println!("{}", t.elapsed() < Duration::from_secs(60));
}
