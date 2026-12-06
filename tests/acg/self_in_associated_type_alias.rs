trait BlockSizeUser {
    type Element;
}

type Block<C> = [<C as BlockSizeUser>::Element; 2];

struct Context<T> {
    block: Block<Self>,
}

impl<T> BlockSizeUser for Context<T> {
    type Element = T;
}

fn main() {
    let context = Context::<u32> { block: [1, 2] };
    println!("{}", context.block[1]);
}
