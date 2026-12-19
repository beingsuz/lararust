use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Error, FnArg, ImplItem, ImplItemFn, ItemImpl, LitStr, Pat, PathArguments, Result, ReturnType, Type, Visibility};

const HOOKS: &[&str] = &[
    "mount", "boot", "booted", "hydrate", "dehydrate", "updating", "updated", "render", "rendering", "rendered", "exception",
];

struct Method {
    ident: syn::Ident,
    asyncness: bool,
    takes_cx: bool,
    args: Vec<(String, Type)>,
    output: Output,
}

enum Output {
    Unit,
    Result(Option<Type>),
    Value,
}

fn is_cx(ty: &Type) -> bool {
    match ty {
        Type::Reference(reference) => is_cx(&reference.elem),
        Type::Path(path) => path.path.segments.last().is_some_and(|s| s.ident == "Cx"),
        _ => false,
    }
}

fn output(ret: &ReturnType) -> Output {
    let ReturnType::Type(_, ty) = ret else {
        return Output::Unit;
    };
    if let Type::Tuple(tuple) = &**ty
        && tuple.elems.is_empty()
    {
        return Output::Unit;
    }
    if let Type::Path(path) = &**ty
        && let Some(last) = path.path.segments.last()
        && last.ident == "Result"
    {
        let inner = match &last.arguments {
            PathArguments::AngleBracketed(args) => args.args.first().and_then(|arg| match arg {
                syn::GenericArgument::Type(Type::Tuple(t)) if t.elems.is_empty() => None,
                syn::GenericArgument::Type(t) => Some(t.clone()),
                _ => None,
            }),
            _ => None,
        };
        return Output::Result(inner);
    }
    Output::Value
}

fn method(item: &ImplItemFn) -> Result<Method> {
    let mut takes_cx = false;
    let mut args = Vec::new();
    for input in &item.sig.inputs {
        let FnArg::Typed(typed) = input else {
            continue;
        };
        if is_cx(&typed.ty) {
            takes_cx = true;
            continue;
        }
        let name = match &*typed.pat {
            Pat::Ident(ident) => ident.ident.to_string(),
            other => return Err(Error::new_spanned(other, "use a plain argument name")),
        };
        args.push((name.trim_start_matches('_').to_owned(), (*typed.ty).clone()));
    }
    Ok(Method {
        ident: item.sig.ident.clone(),
        asyncness: item.sig.asyncness.is_some(),
        takes_cx,
        args,
        output: output(&item.sig.output),
    })
}

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn invoke(method: &Method, args: Vec<TokenStream>) -> TokenStream {
    let ident = &method.ident;
    let cx = method.takes_cx.then(|| quote! { cx, });
    let call = if method.asyncness {
        let names: Vec<_> = (0..args.len()).map(|i| format_ident!("__arg{i}")).collect();
        quote! { { #(let #names = #args;)* ::livewire::__private::boxed(|| self.#ident(#cx #(#names),*)).await } }
    } else {
        quote! { self.#ident(#cx #(#args),*) }
    };
    match &method.output {
        Output::Unit => quote! { { #call; ::livewire::__private::Value::Null } },
        Output::Result(None) => quote! { { #call?; ::livewire::__private::Value::Null } },
        Output::Result(Some(_)) => quote! { ::livewire::__private::returned(&#call?) },
        Output::Value => quote! { ::livewire::__private::returned(&#call) },
    }
}

fn invoke_value(method: &Method, args: Vec<TokenStream>) -> TokenStream {
    let ident = &method.ident;
    let cx = method.takes_cx.then(|| quote! { cx, });
    let call = if method.asyncness {
        let names: Vec<_> = (0..args.len()).map(|i| format_ident!("__arg{i}")).collect();
        quote! { { #(let #names = #args;)* ::livewire::__private::boxed(|| self.#ident(#cx #(#names),*)).await } }
    } else {
        quote! { self.#ident(#cx #(#args),*) }
    };
    match &method.output {
        Output::Result(_) => quote! { #call? },
        _ => call,
    }
}

fn positional(method: &Method) -> Vec<TokenStream> {
    method
        .args
        .iter()
        .enumerate()
        .map(|(index, (name, ty))| quote! { ::livewire::__private::arg::<#ty>(&params, #index, #name)? })
        .collect()
}

fn hook_unit(method: Option<&Method>, args: impl Fn(&Method) -> Vec<TokenStream>) -> TokenStream {
    match method {
        Some(m) => {
            let call = invoke(m, args(m));
            quote! { let _ = #call; }
        }
        None => quote! {},
    }
}

fn computed_accessor(function: &mut ImplItemFn) -> Result<TokenStream> {
    let name = function.sig.ident.clone();
    let key = name.to_string();
    let parsed = method(function)?;
    let ty = match &parsed.output {
        Output::Result(Some(ty)) => ty.clone(),
        Output::Value => match &function.sig.output {
            ReturnType::Type(_, ty) => (**ty).clone(),
            ReturnType::Default => unreachable!(),
        },
        _ => return Err(Error::new_spanned(&function.sig, "a computed property returns a value")),
    };
    if !parsed.args.is_empty() {
        return Err(Error::new_spanned(&function.sig, "a computed property takes no arguments besides the context"));
    }
    let receiver = match function.sig.receiver() {
        Some(receiver) if receiver.mutability.is_some() => quote! { &mut self },
        Some(_) => quote! { &self },
        None => return Err(Error::new_spanned(&function.sig, "a computed property is a method")),
    };
    let inner = format_ident!("__computed_{}", name);
    function.sig.ident = inner.clone();
    function.vis = Visibility::Inherited;
    let compute = invoke_value(&Method { ident: inner, ..parsed }, Vec::new());
    Ok(quote! {
        pub async fn #name(#receiver, cx: &mut ::livewire::Cx<'_>) -> ::livewire::__private::Result<::std::sync::Arc<#ty>> {
            if let Some(value) = cx.__cached::<#ty>(#key) {
                return Ok(value);
            }
            let value = ::std::sync::Arc::new(#compute);
            cx.__cache(#key, value.clone());
            Ok(value)
        }
    })
}

pub fn expand(mut item: ItemImpl) -> Result<TokenStream> {
    let self_ty = item.self_ty.clone();
    let mut actions = Vec::new();
    let mut hooks = std::collections::HashMap::new();
    let mut per_property: Vec<(bool, String, Method)> = Vec::new();
    let mut listeners = Vec::new();
    let mut renderless = Vec::new();
    let mut computed = Vec::new();

    for impl_item in &mut item.items {
        let ImplItem::Fn(function) = impl_item else {
            continue;
        };
        let mut events = Vec::new();
        let mut is_renderless = false;
        let mut is_computed = false;
        let mut kept = Vec::new();
        for attr in function.attrs.drain(..) {
            if attr.path().is_ident("computed") {
                is_computed = true;
            } else if attr.path().is_ident("on") {
                events.push(attr.parse_args::<LitStr>()?.value());
            } else if attr.path().is_ident("renderless") {
                is_renderless = true;
            } else {
                kept.push(attr);
            }
        }
        function.attrs = kept;
        if is_computed {
            let name = function.sig.ident.to_string();
            computed.push(computed_accessor(function)?);
            if !events.is_empty() {
                let wire = camel(&name);
                for event in events {
                    listeners.push(quote! { (#event, #wire) });
                }
                actions.push((name, wire, method(function)?));
            }
            continue;
        }
        let name = function.sig.ident.to_string();
        let parsed = method(function)?;
        if HOOKS.contains(&name.as_str()) {
            hooks.insert(name, parsed);
        } else if let Some(property) = name.strip_prefix("updating_") {
            per_property.push((false, property.to_owned(), parsed));
        } else if let Some(property) = name.strip_prefix("updated_") {
            per_property.push((true, property.to_owned(), parsed));
        } else if matches!(function.vis, Visibility::Public(_)) {
            let wire = camel(&name);
            for event in events {
                listeners.push(quote! { (#event, #wire) });
            }
            if is_renderless {
                renderless.push(wire.clone());
            }
            actions.push((name, wire, parsed));
        }
    }

    let render = hooks.get("render").ok_or_else(|| Error::new(Span::call_site(), "a component needs a render method"))?;
    let render_call = invoke_value(render, Vec::new());
    let rendering = hook_unit(hooks.get("rendering"), |_| Vec::new());
    let rendered = hook_unit(hooks.get("rendered"), |_| vec![quote! { html }]);
    let boot = hook_unit(hooks.get("boot"), |_| Vec::new());
    let booted = hook_unit(hooks.get("booted"), |_| Vec::new());
    let hydrate = hook_unit(hooks.get("hydrate"), |_| Vec::new());
    let dehydrate = hook_unit(hooks.get("dehydrate"), |_| Vec::new());
    let mount = hook_unit(hooks.get("mount"), |m| {
        m.args
            .iter()
            .map(|(name, ty)| {
                let camel = camel(name);
                quote! { ::livewire::__private::named::<#ty>(params, &[#name, #camel])? }
            })
            .collect()
    });
    let mount_names: Vec<String> = hooks.get("mount").map(|m| m.args.iter().flat_map(|(name, _)| [name.to_string(), camel(name)]).collect()).unwrap_or_default();
    let updating = hook_unit(hooks.get("updating"), |_| vec![quote! { path }, quote! { value }]);
    let updated = hook_unit(hooks.get("updated"), |_| vec![quote! { path }, quote! { value }]);
    let property_hook = |after: bool| {
        let arms = per_property.iter().filter(|(a, _, _)| *a == after).map(|(_, property, m)| {
            let args: Vec<TokenStream> = m
                .args
                .iter()
                .enumerate()
                .map(|(index, (name, ty))| {
                    if index == 0 {
                        quote! { ::livewire::__private::typed::<#ty>(value, #name)? }
                    } else {
                        quote! { key.clone() }
                    }
                })
                .collect();
            let call = invoke(m, args);
            quote! { Some(#property) => { let _ = #call; } }
        });
        quote! {
            let key: Option<String> = path.split_once('.').map(|(_, rest)| rest.to_owned());
            match <Self as ::livewire::State>::field_name(path.split('.').next().unwrap_or_default()) {
                #(#arms)*
                _ => {}
            }
        }
    };
    let updating_properties = property_hook(false);
    let updated_properties = property_hook(true);
    let exception = match hooks.get("exception") {
        Some(m) => {
            let ident = &m.ident;
            let cx = m.takes_cx.then(|| quote! { cx, });
            quote! { self.#ident(#cx error) }
        }
        None => quote! { false },
    };
    let action_arms = actions.iter().map(|(name, wire, m)| {
        let call = invoke(m, positional(m));
        if name == wire {
            quote! { #wire => Ok(Some(#call)), }
        } else {
            quote! { #wire | #name => Ok(Some(#call)), }
        }
    });
    let renderless_arms = if renderless.is_empty() {
        quote! { false }
    } else {
        quote! { matches!(method, #(#renderless)|*) }
    };
    let unused = format_ident!("_unused");

    let computed_impl = (!computed.is_empty()).then(|| quote! { impl #self_ty { #(#computed)* } });

    Ok(quote! {
        #item

        #computed_impl

        impl ::livewire::Component for #self_ty {
            fn mount_params() -> &'static [&'static str] {
                &[#(#mount_names),*]
            }

            fn on_mount(
                &mut self,
                cx: &mut ::livewire::Cx<'_>,
                params: &::livewire::__private::Map<String, ::livewire::__private::Value>,
            ) -> impl ::std::future::Future<Output = ::livewire::__private::Result<()>> + Send {
                async move {
                    let #unused = (&cx, &params);
                    #mount
                    #booted
                    Ok(())
                }
            }

            fn on_boot(&mut self, cx: &mut ::livewire::Cx<'_>) -> impl ::std::future::Future<Output = ::livewire::__private::Result<()>> + Send {
                async move {
                    let #unused = &cx;
                    #boot
                    Ok(())
                }
            }

            fn on_hydrate(&mut self, cx: &mut ::livewire::Cx<'_>) -> impl ::std::future::Future<Output = ::livewire::__private::Result<()>> + Send {
                async move {
                    let #unused = &cx;
                    #hydrate
                    #booted
                    Ok(())
                }
            }

            fn on_dehydrate(&mut self, cx: &mut ::livewire::Cx<'_>) -> impl ::std::future::Future<Output = ::livewire::__private::Result<()>> + Send {
                async move {
                    let #unused = &cx;
                    #dehydrate
                    Ok(())
                }
            }

            fn on_updating(
                &mut self,
                cx: &mut ::livewire::Cx<'_>,
                path: &str,
                value: &::livewire::__private::Value,
            ) -> impl ::std::future::Future<Output = ::livewire::__private::Result<()>> + Send {
                async move {
                    let #unused = (&cx, &path, &value);
                    #updating
                    #updating_properties
                    Ok(())
                }
            }

            fn on_updated(
                &mut self,
                cx: &mut ::livewire::Cx<'_>,
                path: &str,
                value: &::livewire::__private::Value,
            ) -> impl ::std::future::Future<Output = ::livewire::__private::Result<()>> + Send {
                async move {
                    let #unused = (&cx, &path, &value);
                    #updated
                    #updated_properties
                    Ok(())
                }
            }

            fn on_call(
                &mut self,
                cx: &mut ::livewire::Cx<'_>,
                method: &str,
                params: Vec<::livewire::__private::Value>,
            ) -> impl ::std::future::Future<Output = ::livewire::__private::Result<Option<::livewire::__private::Value>>> + Send {
                async move {
                    let #unused = (&cx, &params);
                    match method {
                        #(#action_arms)*
                        _ => Ok(None),
                    }
                }
            }

            fn listeners() -> &'static [(&'static str, &'static str)] {
                &[#(#listeners),*]
            }

            fn renderless(method: &str) -> bool {
                #renderless_arms
            }

            fn on_render(&mut self, cx: &mut ::livewire::Cx<'_>) -> impl ::std::future::Future<Output = ::livewire::__private::Result<::livewire::__private::View>> + Send {
                async move {
                    let #unused = &cx;
                    #rendering
                    Ok(#render_call)
                }
            }

            fn on_rendered(&mut self, cx: &mut ::livewire::Cx<'_>, html: &str) -> impl ::std::future::Future<Output = ::livewire::__private::Result<()>> + Send {
                async move {
                    let #unused = (&cx, &html);
                    #rendered
                    Ok(())
                }
            }

            fn on_exception(&mut self, cx: &mut ::livewire::Cx<'_>, error: &::livewire::__private::Error) -> bool {
                let #unused = (&cx, &error);
                #exception
            }
        }
    })
}
