// A blanket projection from a different trait must not supply Iterator::Item.
#![allow(dead_code)]
trait Parallel {
    type Item;
}

trait ParallelRef<'a> {
    type Item;
}

impl<'a, I: 'a + ?Sized> ParallelRef<'a> for I
where
    &'a I: Parallel,
{
    type Item = <&'a I as Parallel>::Item;
}

struct Id {
    name: Option<String>,
}

fn summarize(data: Vec<(&Id, Vec<f64>)>, names: Vec<&String>) {
    for name in names {
        let group: Vec<_> = data
            .iter()
            .by_ref()
            .filter(|&&(id, _)| id.name.as_ref() == Some(name))
            .collect();
        println!("{}", group.len());
    }
}

fn main() {
    let id = Id { name: Some("a".to_string()) };
    summarize(vec![(&id, vec![1.0])], vec![&"a".to_string(), &"b".to_string()]);
}
