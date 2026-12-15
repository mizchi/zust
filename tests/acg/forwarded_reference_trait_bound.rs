trait Policy<B, E> {
    fn choose(&self, b: &B) -> Option<E>;
}

impl<B, E, P: Policy<B, E>> Policy<B, E> for &mut P {
    fn choose(&self, b: &B) -> Option<E> { (**self).choose(b) }
}

fn take<P, B, E>(policy: &P, body: &B)
where
    P: Policy<B, E>,
{
    assert!(policy.choose(body).is_some());
}

fn run<P, B, E>(policy: &mut P, body: &B)
where
    P: Policy<B, E>,
{
    take(&policy, body);
}

struct Prefer;
impl Policy<u8, u16> for Prefer {
    fn choose(&self, n: &u8) -> Option<u16> { Some(*n as u16 + 1) }
}

impl Policy<u8, u32> for Prefer {
    fn choose(&self, _: &u8) -> Option<u32> { None }
}

fn main() {
    run::<_, _, u16>(&mut Prefer, &1u8);
}
