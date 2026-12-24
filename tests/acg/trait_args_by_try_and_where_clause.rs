// Impls of one trait with other arguments for one type, told apart at a path call as rustc does: by the type a
// `?` must give (`let d: Signed = S::de_as(v)?`), and by a where clause of the fn on the type the path names
// (serde_with's duration impls, whose `DeserializeAs<'de, Duration>` impl comes before the `DurationSigned` one).
use std::marker::PhantomData;
use std::time::Duration;

#[derive(Copy, Clone, Debug)]
struct Signed {
    neg: bool,
    d: Duration,
}

impl Signed {
    fn checked_div(mut self, rhs: u32) -> Option<Self> {
        self.d = self.d.checked_div(rhs)?;
        Some(self)
    }
    fn checked_mul(mut self, rhs: u32) -> Option<Self> {
        self.d = self.d.checked_mul(rhs)?;
        Some(self)
    }
    fn to_std(self) -> Result<Duration, String> {
        if self.neg { Err("negative".to_string()) } else { Ok(self.d) }
    }
}

trait De<T> {
    fn de(v: i64) -> Result<T, String>;
}

trait Ser<T> {
    fn ser(t: &T) -> String;
}

struct Strict;
struct Secs<F, S>(PhantomData<(F, S)>);
struct Milli<F, S>(PhantomData<(F, S)>);

impl De<Duration> for Secs<u64, Strict> {
    fn de(v: i64) -> Result<Duration, String> {
        let signed: Signed = Secs::<u64, Strict>::de(v)?;
        signed.to_std()
    }
}

impl De<Signed> for Secs<u64, Strict> {
    fn de(v: i64) -> Result<Signed, String> {
        Ok(Signed { neg: v < 0, d: Duration::from_secs(v.unsigned_abs()) })
    }
}

impl Ser<Duration> for Secs<u64, Strict> {
    fn ser(t: &Duration) -> String {
        format!("{}", t.as_secs())
    }
}

impl Ser<Signed> for Secs<u64, Strict> {
    fn ser(t: &Signed) -> String {
        format!("{}{}", if t.neg { "-" } else { "" }, t.d.as_secs())
    }
}

impl De<Duration> for Milli<u64, Strict> {
    fn de(v: i64) -> Result<Duration, String> {
        let signed: Signed = Milli::<u64, Strict>::de(v)?;
        signed.to_std()
    }
}

impl<F, S> De<Signed> for Milli<F, S>
where
    Secs<F, S>: De<Signed>,
{
    fn de(v: i64) -> Result<Signed, String> {
        let dur = Secs::<F, S>::de(v)?;
        let dur = dur.checked_div(1000).ok_or_else(|| "div".to_string())?;
        Ok(dur)
    }
}

impl<F, S> Ser<Signed> for Milli<F, S>
where
    Secs<F, S>: Ser<Signed>,
{
    fn ser(t: &Signed) -> String {
        let value = t.checked_mul(1000).unwrap();
        Secs::<F, S>::ser(&value)
    }
}

// (a non-generic type, the `?` alone telling the impls apart)
struct Plain;

impl De<Duration> for Plain {
    fn de(v: i64) -> Result<Duration, String> {
        Ok(Duration::from_secs(v as u64))
    }
}

impl De<Signed> for Plain {
    fn de(v: i64) -> Result<Signed, String> {
        Ok(Signed { neg: v < 0, d: Duration::from_secs(v.unsigned_abs()) })
    }
}

fn plain() -> Result<(bool, Duration), String> {
    let a: Signed = Plain::de(-3)?;
    let b: Duration = Plain::de(4)?;
    Ok((a.neg, b))
}

fn main() {
    println!("{:?}", <Secs<u64, Strict> as De<Duration>>::de(7));
    println!("{:?}", <Secs<u64, Strict> as De<Duration>>::de(-7));
    println!("{:?}", <Milli<u64, Strict> as De<Duration>>::de(7000));
    println!("{:?}", <Milli<u64, Strict> as De<Signed>>::de(-3000).map(|s| (s.neg, s.d)));
    let s = Signed { neg: true, d: Duration::from_secs(3) };
    println!("{} {}", <Milli<u64, Strict> as Ser<Signed>>::ser(&s), <Secs<u64, Strict> as Ser<Duration>>::ser(&s.d));
    println!("{:?}", plain());
}
