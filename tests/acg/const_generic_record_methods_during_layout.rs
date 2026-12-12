#![allow(dead_code)]

struct LowerLayout([u8; (MIN.get() as i16 + 10) as usize]);
struct UpperLayout([u8; MAX.get() as usize]);

#[derive(Clone, Copy)]
struct Payload<T> {
    value: T,
}

impl<T> Payload<T> {
    const fn as_inner(&self) -> &T {
        &self.value
    }
}

#[derive(Clone, Copy)]
struct Ranged<const LOW: i8, const HIGH: i8> {
    payload: Payload<i8>,
}

impl<const LOW: i8, const HIGH: i8> Ranged<LOW, HIGH> {
    const fn get(self) -> i8 {
        assert!(LOW <= HIGH);
        let value = *self.payload.as_inner();
        unsafe { core::hint::assert_unchecked(LOW <= value && value <= HIGH) };
        value
    }
}

type RawHours = Ranged<-3, 11>;
type Hours = RawHours;

const MIN: Hours = Ranged::<-3, 11> { payload: Payload::<i8> { value: -3 } };
const MAX: Hours = Ranged::<-3, 11> { payload: Payload::<i8> { value: 11 } };

fn main() {
    assert_eq!(core::mem::size_of::<LowerLayout>(), 7);
    assert_eq!(core::mem::size_of::<UpperLayout>(), 11);
}
