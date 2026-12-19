use clap::Parser;

#[derive(clap_derive::Parser)]
struct Options {
    #[arg(long)]
    count: u32,
}

fn main() {
    let opts = Options::try_parse_from(["survey", "--count", "42"]).unwrap();
    assert_eq!(opts.count, 42);
}
