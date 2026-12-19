mod carbon;
mod checksum;
mod component;
mod config;
mod cx;
mod effects;
mod html;
mod http;
mod lifecycle;
pub mod pagination;
pub mod php_json;
mod record;
mod upload;
pub mod synth;
mod wire;

pub use component::{Component, PropertyError, State, UrlProperty};
pub use config::Config;
pub use cx::{Cx, ErrorBag, Http, OriginalRoute, rule_number};
pub use effects::{Dispatch, Download, Effects};
pub use http::{LivewireServiceProvider, authenticate, endpoint_prefix, forward_foreign_updates, update as update_endpoint};
pub use lifecycle::{BoxFuture, Call, Mounted, Parent, Registry, mount, render_view, update};
pub use pagination::{Links, Paginators};
pub use livewire_rt_macros::{State, component};
pub use carbon::{Carbon, CarbonType, DateValue};
pub use record::{ELOQUENT_COLLECTION, Find, Input, Record, RecordList, Records};
pub use synth::{BackedEnum, Synth, Synthetic};
pub use upload::{DIRECTORY as UPLOAD_DIRECTORY, TemporaryUpload, UploadMeta, UploadRules, preview_file, upload_file};
pub use wire::{Wire, WireError};

#[doc(hidden)]
pub mod __private {
    pub use laravel::http::Request;
    pub use laravel::view::View;
    pub use laravel::{Error, Result};
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    pub use serde_json::{Map, Value};

    pub use crate::lifecycle::boxed;

    pub fn returned<T: Serialize>(value: &T) -> Value {
        serde_json::to_value(value).unwrap_or(Value::Null)
    }

    pub fn typed<T: DeserializeOwned>(value: &Value, name: &str) -> Result<T> {
        serde_json::from_value(value.clone())
            .or_else(|first| match value {
                Value::String(s) => serde_json::from_str(s).map_err(|_| first),
                _ => Err(first),
            })
            .map_err(|e| laravel::abort_with(500, format!("Invalid value for [{name}]: {e}")))
    }

    pub fn arg<T: DeserializeOwned>(params: &[Value], index: usize, name: &str) -> Result<T> {
        typed(params.get(index).unwrap_or(&Value::Null), name)
    }

    pub fn named<T: DeserializeOwned>(params: &Map<String, Value>, names: &[&str]) -> Result<T> {
        let value = names.iter().find_map(|name| params.get(*name)).unwrap_or(&Value::Null);
        typed(value, names[0])
    }
}

pub async fn page<T: Component, R: Registry>(request: laravel::http::Request, component: T) -> laravel::Result<Mounted> {
    let http = Http::new(request);
    mount_with::<T, R>(&http, component, serde_json::Map::new(), None).await
}

pub async fn page_with<T: Component, R: Registry>(
    request: laravel::http::Request,
    component: T,
    params: serde_json::Map<String, serde_json::Value>,
) -> laravel::Result<Mounted> {
    let http = Http::new(request);
    mount_with::<T, R>(&http, component, params, None).await
}

#[inline(never)]
pub fn mount_with<'a, T: Component + 'a, R: Registry>(
    request: &'a Http,
    component: T,
    params: serde_json::Map<String, serde_json::Value>,
    parent: Option<Parent>,
) -> BoxFuture<'a, laravel::Result<Mounted>> {
    Box::pin(mount::<T, R>(request, component, params, parent))
}

#[inline(never)]
pub fn mount_boxed<'a, T: Component + Default + 'a, R: Registry>(
    request: &'a Http,
    params: serde_json::Map<String, serde_json::Value>,
    parent: Option<Parent>,
) -> BoxFuture<'a, laravel::Result<Option<Mounted>>> {
    let mounting = mount_with::<T, R>(request, T::default(), params, parent);
    Box::pin(async move { mounting.await.map(Some) })
}

#[inline(never)]
pub fn update_boxed<'a, T: Component + 'a, R: Registry>(
    request: &'a Http,
    snapshot: serde_json::Map<String, serde_json::Value>,
    updates: serde_json::Map<String, serde_json::Value>,
    calls: Vec<Call>,
) -> BoxFuture<'a, laravel::Result<Option<(serde_json::Map<String, serde_json::Value>, Effects)>>> {
    let updating: BoxFuture<'a, _> = Box::pin(update::<T, R>(request, snapshot, updates, calls));
    Box::pin(async move { updating.await.map(Some) })
}

impl<A: Registry, B: Registry> Registry for (A, B) {
    fn knows(name: &str) -> bool {
        A::knows(name) || B::knows(name)
    }

    fn mount<'a>(
        request: &'a Http,
        name: &'a str,
        params: serde_json::Map<String, serde_json::Value>,
        parent: Option<Parent>,
    ) -> BoxFuture<'a, laravel::Result<Option<Mounted>>> {
        Box::pin(async move {
            let first_parent = parent.as_ref().map(|p| Parent { id: p.id.clone(), key: p.key.clone() });
            match A::mount(request, name, params.clone(), first_parent).await? {
                Some(mounted) => Ok(Some(mounted)),
                None => B::mount(request, name, params, parent).await,
            }
        })
    }

    fn update<'a>(
        request: &'a Http,
        snapshot: serde_json::Map<String, serde_json::Value>,
        updates: serde_json::Map<String, serde_json::Value>,
        calls: Vec<Call>,
    ) -> BoxFuture<'a, laravel::Result<Option<(serde_json::Map<String, serde_json::Value>, Effects)>>> {
        Box::pin(async move {
            match A::update(request, snapshot.clone(), updates.clone(), calls.clone()).await? {
                Some(done) => Ok(Some(done)),
                None => B::update(request, snapshot, updates, calls).await,
            }
        })
    }
}

impl Mounted {
    pub fn html(&self) -> laravel::view::Html {
        laravel::view::Html::raw(self.html.clone())
    }
}

#[macro_export]
macro_rules! components {
    ($vis:vis struct $name:ident { $($component:ty),* $(,)? }) => {
        $vis struct $name;

        impl $crate::Registry for $name {
            fn knows(name: &str) -> bool {
                false $(|| name == <$component as $crate::State>::NAME)*
            }

            fn mount<'a>(
                request: &'a $crate::Http,
                name: &'a str,
                params: $crate::__private::Map<String, $crate::__private::Value>,
                parent: Option<$crate::Parent>,
            ) -> $crate::BoxFuture<'a, $crate::__private::Result<Option<$crate::Mounted>>> {
                $(
                    if name == <$component as $crate::State>::NAME {
                        return $crate::mount_boxed::<$component, Self>(request, params, parent);
                    }
                )*
                Box::pin(async { Ok(None) })
            }

            fn update<'a>(
                request: &'a $crate::Http,
                snapshot: $crate::__private::Map<String, $crate::__private::Value>,
                updates: $crate::__private::Map<String, $crate::__private::Value>,
                calls: Vec<$crate::Call>,
            ) -> $crate::BoxFuture<'a, $crate::__private::Result<Option<(
                $crate::__private::Map<String, $crate::__private::Value>,
                $crate::Effects,
            )>>> {
                let name = snapshot
                    .get("memo")
                    .and_then(|memo| memo.get("name"))
                    .and_then(|name| name.as_str())
                    .unwrap_or_default()
                    .to_owned();
                $(
                    if name == <$component as $crate::State>::NAME {
                        return $crate::update_boxed::<$component, Self>(request, snapshot, updates, calls);
                    }
                )*
                Box::pin(async { Ok(None) })
            }
        }
    };
}
