// A closure that a statement of a block binds, where the block is an argument of a call: its result is known to the
// statements after it, as anywhere else
#[derive(Debug, Clone)]
pub struct Owner {
    base: String,
    bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct Out {
    count: usize,
}

fn names(list: &[String]) -> usize {
    list.len()
}

fn id<T>(t: T) -> T {
    t
}

fn summary(owner: Option<&Owner>) -> Result<Out, String> {
    Ok(Out {
        count: {
            let named = |o: &Owner| vec![o.base.clone(), String::from("b")];
            names(&owner.map(named).unwrap_or_default())
        },
    })
}

fn main() {
    let owner = Owner { base: String::from("a"), bytes: vec![1, 2, 3] };
    println!("{:?} {:?}", summary(Some(&owner)), summary(None));
    let some = Some(&owner);
    let first = Some({
        let named = |o: &Owner| vec![o.base.clone()];
        names(&some.map(named).unwrap_or_default())
    });
    let second = id(id({
        let bytes = |o: &Owner| o.bytes.clone();
        let total = |b: &[u8]| b.iter().map(|x| *x as u32).sum::<u32>();
        total(&some.map(bytes).unwrap_or_default())
    }));
    let third = Some(1usize).map(|n| {
        let named = |o: &Owner| vec![o.base.clone(); 2];
        n + names(&some.map(named).unwrap_or_default())
    });
    println!("{first:?} {second} {third:?}");
}
