#[derive(Debug, PartialEq, strum_macros::EnumString, strum_macros::Display)]
#[strum(serialize_all = "kebab-case")]
enum Tier {
    BuildReady,
}

fn main() {
    assert_eq!("build-ready".parse::<Tier>().unwrap(), Tier::BuildReady);
    let name = Tier::BuildReady.to_string();
    assert_eq!(name.as_str(), "build-ready");
}
