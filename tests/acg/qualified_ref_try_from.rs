struct Trie<T>(T);
type Alias = Trie<u16>;

fn reuse(input: &Alias) -> &Alias {
    < &Alias >::try_from(input).unwrap()
}

fn main() {
    let value = Trie(31u16);
    let same = reuse(&value);
    println!("{} {}", same.0, std::ptr::eq(same, &value));
}
