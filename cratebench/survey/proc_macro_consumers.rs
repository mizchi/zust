use std::collections::HashMap;
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use quote::quote;
use time::macros::{date, time};

#[derive(Clone, Copy, PartialEq, Eq, Debug, strum::EnumString, strum::Display)]
#[strum(serialize_all = "kebab-case")]
enum Tier {
    BuildReady,
}

#[async_trait]
trait Catalog {
    async fn count(&self) -> u8;
}

struct DefaultCatalog(u8);

#[async_trait]
impl Catalog for DefaultCatalog {
    async fn count(&self) -> u8 {
        self.0
    }
}

fn main() {
    let pattern: Box<syn::Pat> = syn::parse_quote!(_);
    assert!(matches!(*pattern, syn::Pat::Wild(_)));

    let mut tokens = HashMap::new();
    tokens.insert(1u8, vec![quote!(first), quote!(second)]);
    let words = &tokens[&1u8];
    let rendered = quote!(#(#words),*);
    let rendered = rendered.to_string();
    assert_eq!(rendered.as_str(), "first , second");

    let separated: syn::punctuated::Punctuated<_, syn::Token![,]> =
        vec![quote!(first), quote!(second)].into_iter().collect();
    let rendered = quote!(#separated);
    let rendered = rendered.to_string();
    assert_eq!(rendered.as_str(), "first , second");

    assert_eq!("build-ready".parse::<Tier>().unwrap(), Tier::BuildReady);
    let name = Tier::BuildReady.to_string();
    assert_eq!(name.as_str(), "build-ready");

    let day = date!(2024 - 02 - 29);
    let hour = time!(21:08:05);
    assert_eq!(day.day(), 29);
    assert_eq!(hour.hour(), 21);

    let catalog: &dyn Catalog = &DefaultCatalog(7);
    let mut pending = catalog.count();
    let mut context = Context::from_waker(Waker::noop());
    assert!(matches!(
        pending.as_mut().poll(&mut context),
        Poll::Ready(7)
    ));
}
