#[derive(Clone, Debug, PartialEq)]
struct Name(Vec<u8>);

impl Name {
    fn to_owned(&self) -> u8 { 7 }
}

impl std::ops::Deref for Name {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.0 }
}

struct State {
    owned: Option<Name>,
}

fn choose(state: &mut State, selected: Option<&Name>) {
    state.owned = selected.map(ToOwned::to_owned);
}

fn main() {
    let name = Name(vec![1, 2]);
    let mut state = State { owned: None };
    choose(&mut state, Some(&name));
    assert_eq!(state.owned, Some(name.clone()));
    let inferred = Some(&name).map(ToOwned::to_owned);
    assert_eq!(inferred.unwrap().0, vec![1, 2]);
    assert_eq!(name.to_owned(), 7);
    let convert: fn(&Name) -> Name = ToOwned::to_owned;
    assert_eq!(convert(&name), name);

    let text: Option<String> = Some("ab").map(ToOwned::to_owned);
    let bytes: Option<Vec<u8>> = Some(&[3u8, 4][..]).map(ToOwned::to_owned);
    assert_eq!(text.unwrap(), "ab");
    assert_eq!(bytes.unwrap(), vec![3, 4]);
}
