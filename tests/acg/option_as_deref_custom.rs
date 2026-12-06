use std::borrow::Cow;
use std::ops::Deref;
use std::rc::Rc;

struct Word(String);
impl Deref for Word {
    type Target = str;
    fn deref(&self) -> &str {
        self.0.as_str()
    }
}

fn borrow_word(option: &Option<Word>) -> &str {
    option.as_deref().unwrap()
}

fn through_bound<T: Deref>(option: &Option<T>) -> Option<&T::Target> {
    option.as_deref()
}

fn main() {
    let word = Some(Word("one".to_string()));
    println!("{} {}", borrow_word(&word), through_bound(&word).unwrap());
    let cow = Some(Cow::Borrowed("two"));
    let string = Some("three".to_string());
    let boxed = Some(Box::new(4u32));
    let rc = Some(Rc::new(5u32));
    println!("{} {} {} {}", cow.as_deref().unwrap(), string.as_deref().unwrap(), *boxed.as_deref().unwrap(), *rc.as_deref().unwrap());
}
