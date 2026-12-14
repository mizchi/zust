struct Message<'a>(&'a mut [u8]);
fn record<'a>(message: Message<'a>, destination: &mut Option<Message<'a>>) -> &'static usize {
    *destination = Some(message);
    &2
}

fn main() {
    let mut bytes = vec![1u8, 2];
    let mut stored = None;
    let message = Some(Message(&mut bytes));
    let result = message.map(|message| record(message, &mut stored));
    bytes.clear();
    assert_eq!(result, Some(&2));
    assert_eq!(stored.unwrap().0.len(), 2);
}
