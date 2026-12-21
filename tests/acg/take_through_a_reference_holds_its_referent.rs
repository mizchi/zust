// A value taken out through a reference (`r.take()` of `r: &mut Option<T>`) holds what the reference points to, not
// the loan of the place it borrows: returning it is fine, whether the reference is a local, a field of a projection
// or a pattern's binding of a pin projection (tower's buffer `ResponseFuture::poll`).
use std::fmt::Display;
use std::pin::Pin;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

struct Proj<'a> {
    item: &'a mut Option<Box<dyn Display>>,
}

fn take_field(mut slot: Option<Box<dyn Display>>) -> Option<Box<dyn Display>> {
    let p = Proj { item: &mut slot };
    p.item.take()
}

fn take_local(mut slot: Option<Box<dyn Display>>) -> Option<Box<dyn Display>> {
    let r: &mut Option<Box<dyn Display>> = &mut slot;
    r.take()
}

fn take_inferred(mut slot: Option<Box<dyn Display>>) -> Option<Box<dyn Display>> {
    let r = &mut slot;
    r.take()
}

fn take_nested(mut state: Option<BoxError>) -> Result<u8, BoxError> {
    let e = &mut state;
    Err(e.take().expect("x"))
}

struct ErrProj<'a> {
    error: &'a mut Option<BoxError>,
}

fn project<'a>(e: &'a mut Option<BoxError>) -> ErrProj<'a> {
    ErrProj { error: e }
}

fn take_matched(mut state: Option<BoxError>) -> Result<u8, BoxError> {
    match project(&mut state) {
        ErrProj { error } => Err(error.take().expect("x")),
    }
}

fn take_through_option(state: &mut Option<BoxError>) -> Result<u8, BoxError> {
    let mut local = Some(state);
    let r: &mut Option<BoxError> = local.as_mut().unwrap();
    match project(r) {
        ErrProj { error } => Err(error.take().expect("x")),
    }
}

enum State {
    Failed { error: Option<BoxError> },
    Done,
}

enum StateProj<'pin> {
    Failed { error: &'pin mut Option<BoxError> },
    Done,
}

impl State {
    fn project<'pin>(self: Pin<&'pin mut Self>) -> StateProj<'pin> {
        unsafe {
            match self.get_unchecked_mut() {
                Self::Failed { error } => StateProj::Failed { error },
                Self::Done => StateProj::Done,
            }
        }
    }
}

fn poll(mut state: Pin<&mut State>) -> Result<u8, BoxError> {
    match state.as_mut().project() {
        StateProj::Failed { error } => {
            return Err(error.take().expect("polled after error"));
        }
        StateProj::Done => Ok(7),
    }
}

fn main() {
    println!("{}", take_field(Some(Box::new(1))).unwrap());
    println!("{}", take_local(Some(Box::new("two"))).unwrap());
    println!("{}", take_inferred(Some(Box::new(3.5))).unwrap());
    println!("{:?}", take_nested(Some("nested".into())).map_err(|e| e.to_string()));
    println!("{:?}", take_matched(Some("matched".into())).map_err(|e| e.to_string()));
    let mut s: Option<BoxError> = Some("through".into());
    println!("{:?} {}", take_through_option(&mut s).map_err(|e| e.to_string()), s.is_none());
    let mut f = Box::pin(State::Failed { error: Some("closed".into()) });
    println!("{:?}", poll(f.as_mut()).map_err(|e| e.to_string()));
    let mut d = Box::pin(State::Done);
    println!("{:?}", poll(d.as_mut()).map_err(|e| e.to_string()));
}
