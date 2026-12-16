use std::borrow::BorrowMut;

struct State {
    value: u8,
}

fn bump_state<R: BorrowMut<State>>(mut value: R) -> u8 {
    value.borrow_mut().value += 1;
    value.borrow_mut().value
}

fn bump_slice<R: BorrowMut<[u8]>>(mut value: R) -> u8 {
    value.borrow_mut()[0] += 1;
    value.borrow_mut()[0]
}

fn bump_text<R: BorrowMut<str>>(mut value: R) -> String {
    value.borrow_mut().make_ascii_uppercase();
    value.borrow_mut().to_string()
}

fn bump_item<R: BorrowMut<u8>>(mut value: R) -> u8 {
    *value.borrow_mut() += 1;
    *value.borrow_mut()
}

fn main() {
    assert_eq!(bump_state(State { value: 3 }), 4);
    assert_eq!(bump_slice(vec![1u8]), 2);
    assert_eq!(bump_slice([2u8, 5]), 3);
    assert_eq!(bump_text("ab".to_string()), "AB");
    assert_eq!(bump_item(Box::new(1u8)), 2);

    let mut state = State { value: 3 };
    let view: &mut State = state.borrow_mut();
    view.value += 1;
    assert_eq!(state.value, 4);

    let mut values = vec![1u8, 2];
    let view: &mut [u8] = values.borrow_mut();
    view[0] = 9;
    assert_eq!(values, [9, 2]);

    let mut text = "ab".to_string();
    let view: &mut str = text.borrow_mut();
    view.make_ascii_uppercase();
    assert_eq!(text, "AB");

    let mut item = Box::new(1u8);
    let view: &mut u8 = item.borrow_mut();
    *view += 1;
    assert_eq!(*item, 2);

    let mut array = [1u8, 2];
    let view: &mut [u8] = array.borrow_mut();
    view[1] = 7;
    assert_eq!(array, [1, 7]);

    let cell = std::cell::RefCell::new(5u8);
    *cell.borrow_mut() += 1;
    assert_eq!(*cell.borrow(), 6);
}
