use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Fields, LitStr, Result};

struct Url {
    alias: Option<String>,
    history: bool,
    keep: bool,
    except: Option<String>,
    nullable: bool,
}

struct Field {
    ident: syn::Ident,
    wire: String,
    locked: bool,
    skip: bool,
    pagination: bool,
    url: Option<Url>,
}

fn parse_field(field: &syn::Field) -> Result<Field> {
    let ident = field.ident.clone().ok_or_else(|| Error::new_spanned(field, "named fields only"))?;
    let mut parsed = Field { wire: syn::ext::IdentExt::unraw(&ident).to_string(), ident, locked: false, skip: false, pagination: false, url: None };
    for attr in field.attrs.iter().filter(|a| a.path().is_ident("livewire")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("locked") {
                parsed.locked = true;
            } else if meta.path.is_ident("skip") {
                parsed.skip = true;
            } else if meta.path.is_ident("pagination") {
                parsed.pagination = true;
            } else if meta.path.is_ident("rename") {
                parsed.wire = meta.value()?.parse::<LitStr>()?.value();
            } else if meta.path.is_ident("url") {
                let mut url = Url { alias: None, history: false, keep: false, except: None, nullable: false };
                if meta.input.peek(syn::token::Paren) {
                    meta.parse_nested_meta(|inner| {
                        if inner.path.is_ident("as") {
                            url.alias = Some(inner.value()?.parse::<LitStr>()?.value());
                        } else if inner.path.is_ident("history") {
                            url.history = true;
                        } else if inner.path.is_ident("keep") {
                            url.keep = true;
                        } else if inner.path.is_ident("nullable") {
                            url.nullable = true;
                        } else if inner.path.is_ident("except") {
                            url.except = Some(inner.value()?.parse::<LitStr>()?.value());
                        } else {
                            return Err(inner.error("unknown url option"));
                        }
                        Ok(())
                    })?;
                }
                parsed.url = Some(url);
            } else {
                return Err(meta.error("unknown livewire field option"));
            }
            Ok(())
        })?;
    }
    Ok(parsed)
}

pub fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut name = None;
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("livewire")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                name = Some(meta.value()?.parse::<LitStr>()?);
                Ok(())
            } else {
                Err(meta.error("unknown livewire option"))
            }
        })?;
    }
    let name = name.ok_or_else(|| Error::new_spanned(&input.ident, "missing #[livewire(name = \"...\")]"))?;
    let Data::Struct(data) = &input.data else {
        return Err(Error::new_spanned(&input.ident, "State derives on structs"));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(Error::new_spanned(&input.ident, "State needs named fields"));
    };
    let fields: Vec<Field> = named.named.iter().map(parse_field).collect::<Result<_>>()?;
    let wired: Vec<&Field> = fields.iter().filter(|f| !f.skip).collect();
    let ident = &input.ident;
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();

    let dehydrate = wired.iter().map(|f| {
        let (field, wire) = (&f.ident, &f.wire);
        quote! { data.insert(#wire.to_owned(), ::livewire::Wire::dehydrate(&self.#field)); }
    });
    let hydrate = wired.iter().map(|f| {
        let (field, wire) = (&f.ident, &f.wire);
        quote! { if let Some(value) = data.remove(#wire) { self.#field = ::livewire::Wire::hydrate(value)?; } }
    });
    let load = wired.iter().map(|f| {
        let field = &f.ident;
        quote! { ::livewire::Wire::load(&mut self.#field).await?; }
    });
    let update = wired.iter().map(|f| {
        let (field, wire) = (&f.ident, &f.wire);
        if f.locked {
            return quote! { #wire => Err(::livewire::PropertyError::Locked(#wire.to_owned())), };
        }
        quote! {
            #wire => match ::livewire::Wire::update(&mut self.#field, path, value) {
                Ok(()) | Err(::livewire::WireError::Empty) => Ok(()),
                Err(error) => Err(::livewire::PropertyError::Wire(#wire.to_owned(), error)),
            },
        }
    });
    let assign = wired.iter().map(|f| {
        let (field, wire) = (&f.ident, &f.wire);
        let snake = syn::ext::IdentExt::unraw(&f.ident).to_string();
        let names = if snake == *wire { quote! { #wire } } else { quote! { #wire | #snake } };
        quote! { #names => { ::livewire::Wire::update(&mut self.#field, rest, value)?; Ok(true) } }
    });
    let getters = wired.iter().map(|f| {
        let (field, wire) = (&f.ident, &f.wire);
        quote! { #wire => Some(::livewire::Wire::dehydrate(&self.#field)), }
    });
    let field_names = wired.iter().map(|f| {
        let (wire, snake) = (&f.wire, syn::ext::IdentExt::unraw(&f.ident).to_string());
        quote! { #wire => Some(#snake), }
    });
    let urls = wired.iter().filter_map(|f| {
        let url = f.url.as_ref()?;
        let wire = &f.wire;
        let alias = match &url.alias {
            Some(alias) => quote! { Some(#alias) },
            None => quote! { None },
        };
        let except = match &url.except {
            Some(except) => quote! { Some(#except) },
            None => quote! { None },
        };
        let (history, keep, nullable) = (url.history, url.keep, url.nullable);
        Some(quote! { ::livewire::UrlProperty { property: #wire, alias: #alias, history: #history, keep: #keep, except: #except, nullable: #nullable } })
    });
    let pagination_urls = wired.iter().filter(|f| f.pagination).map(|f| {
        let property = format!("{}.page", f.wire);
        quote! { ::livewire::UrlProperty { property: #property, alias: Some("page"), history: true, keep: false, except: None, nullable: false } }
    });
    let paginators = match wired.iter().find(|f| f.pagination) {
        Some(f) => {
            let field = &f.ident;
            quote! { Some(&mut self.#field) }
        }
        None => quote! { None },
    };

    Ok(quote! {
        impl #impl_generics ::livewire::State for #ident #type_generics #where_clause {
            const NAME: &'static str = #name;
            const URLS: &'static [::livewire::UrlProperty] = &[#(#urls,)* #(#pagination_urls,)*];

            fn state_dehydrate(&self) -> ::livewire::__private::Map<String, ::livewire::__private::Value> {
                let mut data = ::livewire::__private::Map::new();
                #(#dehydrate)*
                data
            }

            fn state_hydrate(
                &mut self,
                mut data: ::livewire::__private::Map<String, ::livewire::__private::Value>,
            ) -> Result<(), ::livewire::WireError> {
                #(#hydrate)*
                Ok(())
            }

            fn state_load(&mut self) -> impl ::std::future::Future<Output = ::livewire::__private::Result<()>> + Send {
                async move {
                    #(#load)*
                    Ok(())
                }
            }

            fn state_update(
                &mut self,
                property: &str,
                path: &[&str],
                value: ::livewire::__private::Value,
            ) -> Result<(), ::livewire::PropertyError> {
                match property {
                    #(#update)*
                    _ => Err(::livewire::PropertyError::NotFound(property.to_owned())),
                }
            }

            fn state_assign(&mut self, property: &str, value: ::livewire::__private::Value) -> Result<bool, ::livewire::WireError> {
                let segments: Vec<&str> = property.split('.').collect();
                let rest = &segments[1..];
                match segments[0] {
                    #(#assign)*
                    _ => Ok(false),
                }
            }

            fn state_get(&self, property: &str) -> Option<::livewire::__private::Value> {
                match property {
                    #(#getters)*
                    _ => None,
                }
            }

            fn field_name(property: &str) -> Option<&'static str> {
                match property {
                    #(#field_names)*
                    _ => None,
                }
            }

            fn paginators(&mut self) -> Option<&mut ::livewire::pagination::Paginators> {
                #paginators
            }
        }
    })
}
