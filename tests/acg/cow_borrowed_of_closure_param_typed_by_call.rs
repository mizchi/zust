// `Cow::Borrowed(name)` where name is a closure's parameter only a later call types (target-lexicon's `let
// darwin_version = |name, deployment_target| ..`): the Cow is the one of what the call passes, a `&'static str`
use std::borrow::Cow;

#[derive(Clone, Copy)]
struct DeploymentTarget {
    major: u16,
    minor: u8,
    patch: u8,
}

enum Os {
    Darwin(Option<DeploymentTarget>),
    Ios(Option<DeploymentTarget>),
    Linux,
}

impl Os {
    fn into_str(self) -> Cow<'static, str> {
        use Os::*;
        let darwin_version = |name, deployment_target| {
            if let Some(DeploymentTarget { major, minor, patch }) = deployment_target {
                Cow::Owned(format!("{}{}.{}.{}", name, major, minor, patch))
            } else {
                Cow::Borrowed(name)
            }
        };
        match self {
            Darwin(t) => darwin_version("darwin", t),
            Ios(t) => darwin_version("ios", t),
            Linux => Cow::Borrowed("linux"),
        }
    }
}

fn main() {
    let t = Some(DeploymentTarget { major: 14, minor: 2, patch: 1 });
    println!("{} {} {}", Os::Darwin(t).into_str(), Os::Ios(None).into_str(), Os::Linux.into_str());
    let plain = |name| Cow::Borrowed(name);
    let x: Cow<'static, str> = plain("z");
    let words = |w, n: usize| if n > 1 { Cow::Owned(format!("{w}s")) } else { Cow::Borrowed(w) };
    println!("{} {} {}", x, words("cat", 2), words("dog", 1));
    let bytes = |b| Cow::Borrowed(b);
    let y: Cow<'static, [u8]> = bytes(&[1u8, 2][..]);
    println!("{:?} {}", y, matches!(y, Cow::Borrowed(_)));
}
