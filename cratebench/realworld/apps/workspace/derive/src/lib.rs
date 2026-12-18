//! `#[derive(Describe)]`: an inherent `describe()` that names the type and its fields (or variants), the kind of
//! derive a workspace keeps for itself next to the crates that use it.

use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::quote;
use syn::{parse_macro_input, Data, DeriveInput, Fields, LitStr};

#[proc_macro_derive(Describe)]
pub fn describe(input: TokenStream) -> TokenStream {
    let ast = parse_macro_input!(input as DeriveInput);
    let name = &ast.ident;
    let parts: Vec<String> = match &ast.data {
        Data::Struct(s) => match &s.fields {
            Fields::Named(f) => f.named.iter().filter_map(|f| f.ident.as_ref()).map(|i| i.to_string()).collect(),
            Fields::Unnamed(f) => (0..f.unnamed.len()).map(|i| i.to_string()).collect(),
            Fields::Unit => vec![],
        },
        Data::Enum(e) => e.variants.iter().map(|v| v.ident.to_string()).collect(),
        Data::Union(_) => {
            return syn::Error::new(Span::call_site(), "Describe: not for unions").to_compile_error().into();
        }
    };
    let text = LitStr::new(&format!("{} {{ {} }}", name, parts.join(", ")), Span::call_site());
    let (impl_generics, ty_generics, where_clause) = ast.generics.split_for_impl();
    quote! {
        impl #impl_generics #name #ty_generics #where_clause {
            pub fn describe() -> &'static str {
                #text
            }
        }
    }
    .into()
}
