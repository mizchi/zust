mod api {
    mod format {
        pub struct Compact;
        pub struct Rich;
    }

    #[cfg(not(feature = "rich"))]
    pub use format::Compact;
    #[cfg(feature = "rich")]
    pub use format::Rich;

    pub use Selected as DefaultFormatter;
    #[cfg(not(feature = "rich"))]
    pub use Compact as Selected;
    #[cfg(feature = "rich")]
    pub use Rich as Selected;

    pub struct Message<F = DefaultFormatter>(pub F);
}

#[cfg(not(feature = "rich"))]
use api::DefaultFormatter as Formatter;
#[cfg(feature = "rich")]
use api::DefaultFormatter as Formatter;

type Message = api::Message<api::DefaultFormatter>;

fn main() {
    let formatter = Formatter;
    let message: api::Message = api::Message(formatter);
    let _: Message = message;
    println!("selected formatter");
}
