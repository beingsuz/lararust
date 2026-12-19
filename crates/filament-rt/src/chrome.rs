use std::marker::PhantomData;

use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::prelude::*;
use laravel::view::View;
use livewire::{BoxFuture, Call, Component, Cx, Effects, Http, Mounted, Parent, PropertyError, Registry, UrlProperty, WireError};
use serde_json::{Map, Value, json};

use crate::notify::Notifications;
use crate::resource::Admin;

const ACTION_URLS: &[UrlProperty] = &[
    UrlProperty { property: "defaultAction", alias: Some("action"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionArguments", alias: Some("actionArguments"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionContext", alias: Some("actionContext"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableAction", alias: Some("tableAction"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableActionRecord", alias: Some("tableActionRecord"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultTableActionArguments", alias: Some("tableActionArguments"), history: false, keep: false, except: None, nullable: false },
    UrlProperty { property: "defaultActionComponent", alias: Some("actionComponent"), history: false, keep: false, except: None, nullable: false },
];

macro_rules! plain_state {
    ($ty:ident, $name:expr, $urls:expr, $data:expr) => {
        impl<A: Admin> livewire::State for $ty<A> {
            const NAME: &'static str = $name;
            const URLS: &'static [UrlProperty] = $urls;

            fn state_dehydrate(&self) -> Map<String, Value> {
                match $data {
                    Value::Object(map) => map,
                    _ => Map::new(),
                }
            }

            fn state_hydrate(&mut self, _data: Map<String, Value>) -> Result<(), WireError> {
                Ok(())
            }

            async fn state_load(&mut self) -> laravel::Result<()> {
                Ok(())
            }

            fn state_update(&mut self, property: &str, _path: &[&str], _value: Value) -> Result<(), PropertyError> {
                Err(PropertyError::NotFound(property.to_owned()))
            }

            fn state_assign(&mut self, _property: &str, _value: Value) -> Result<bool, WireError> {
                Ok(false)
            }

            fn field_name(_property: &str) -> Option<&'static str> {
                None
            }

            fn paginators(&mut self) -> Option<&mut livewire::Paginators> {
                None
            }
        }

        impl<A: Admin> Default for $ty<A> {
            fn default() -> Self {
                $ty(PhantomData)
            }
        }
    };
}

fn actions_data() -> Value {
    json!({
        "mountedActions": [[], {"s": "arr"}],
        "defaultAction": null,
        "defaultActionArguments": null,
        "defaultActionContext": null,
        "defaultTableAction": null,
        "defaultTableActionRecord": null,
        "defaultTableActionArguments": null,
        "defaultActionComponent": null,
        "hasDefaultActionMounted": false,
        "hasDefaultTableActionMounted": false,
        "componentFileAttachments": [[], {"s": "arr"}],
        "areSchemaStateUpdateHooksDisabledForTesting": false,
        "discoveredSchemaNames": [[], {"s": "arr"}],
        "loadedLazySchemas": [[], {"s": "arr"}],
    })
}

pub struct Topbar<A>(PhantomData<fn() -> A>);
pub struct Sidebar<A>(PhantomData<fn() -> A>);
pub struct GlobalSearch<A>(PhantomData<fn() -> A>);

plain_state!(Topbar, "Filament\\Livewire\\Topbar", ACTION_URLS, actions_data());
plain_state!(Sidebar, "Filament\\Livewire\\Sidebar", ACTION_URLS, actions_data());
plain_state!(GlobalSearch, "Filament\\Livewire\\GlobalSearch", &[], json!({"search": ""}));

macro_rules! chrome_component {
    ($ty:ident, $listeners:expr, |$cx:ident| $render:expr) => {
        impl<A: Admin> Component for $ty<A> {
            async fn on_mount(&mut self, cx: &mut Cx<'_>, _params: &Map<String, Value>) -> laravel::Result<()> {
                A::panel().memo(cx);
                Ok(())
            }

            async fn on_boot(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<()> {
                Ok(())
            }

            async fn on_hydrate(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<()> {
                Ok(())
            }

            async fn on_dehydrate(&mut self, _cx: &mut Cx<'_>) -> laravel::Result<()> {
                Ok(())
            }

            async fn on_updating(&mut self, _cx: &mut Cx<'_>, _path: &str, _value: &Value) -> laravel::Result<()> {
                Ok(())
            }

            async fn on_updated(&mut self, _cx: &mut Cx<'_>, _path: &str, _value: &Value) -> laravel::Result<()> {
                Ok(())
            }

            async fn on_call(&mut self, _cx: &mut Cx<'_>, _method: &str, _params: Vec<Value>) -> laravel::Result<Option<Value>> {
                Ok(None)
            }

            fn listeners() -> &'static [(&'static str, &'static str)] {
                $listeners
            }

            fn renderless(_method: &str) -> bool {
                false
            }

            async fn on_render(&mut self, $cx: &mut Cx<'_>) -> laravel::Result<View> {
                $render
            }

            async fn on_rendered(&mut self, _cx: &mut Cx<'_>, _html: &str) -> laravel::Result<()> {
                Ok(())
            }

            fn on_exception(&mut self, _cx: &mut Cx<'_>, _error: &laravel::Error) -> bool {
                false
            }
        }
    };
}

chrome_component!(Topbar, &[("refresh-topbar", "$refresh")], |cx| {
    let user = A::user(cx.request()).await?.ok_or_else(|| laravel::abort(401))?;
    let context = json!({"base": laravel::url::to(""), "brand": A::panel().brand, "user_name": A::name(&user), "avatar": A::avatar(&user).await?});
    Ok(laravel::view::view("filament.topbar", context))
});

chrome_component!(Sidebar, &[("refresh-sidebar", "$refresh")], |cx| {
    let active = format!("/{}", cx.request().path().trim_start_matches('/'));
    let panel = A::panel();
    let user = A::user(cx.request()).await?.ok_or_else(|| laravel::abort(401))?;
    let groups = panel.groups(&active, &A::navigation(&user).await?);
    Ok(laravel::view::view("filament.sidebar", json!({"id": cx.id(), "base": laravel::url::to(""), "brand": panel.brand, "groups": groups})))
});

chrome_component!(GlobalSearch, &[], |cx| Ok(laravel::view::view("filament.global_search", json!({"id": cx.id(), "base": laravel::url::to("")}))));

pub struct Chrome<A>(PhantomData<fn() -> A>);

impl<A: Admin> Registry for Chrome<A> {
    fn mount<'a>(request: &'a Http, name: &'a str, params: Map<String, Value>, parent: Option<Parent>) -> BoxFuture<'a, laravel::Result<Option<Mounted>>> {
        Box::pin(async move {
            if name == <GlobalSearch<A> as livewire::State>::NAME {
                return livewire::mount::<GlobalSearch<A>, Self>(request, GlobalSearch::default(), params, parent).await.map(Some);
            }
            Ok(None)
        })
    }

    fn update<'a>(
        _request: &'a Http,
        _snapshot: Map<String, Value>,
        _updates: Map<String, Value>,
        _calls: Vec<Call>,
    ) -> BoxFuture<'a, laravel::Result<Option<(Map<String, Value>, Effects)>>> {
        Box::pin(async { Ok(None) })
    }

    fn knows(_name: &str) -> bool {
        false
    }
}

pub async fn page<A: Admin, P: Component, R: Registry>(request: Request, component: P, params: Map<String, Value>, title: String) -> laravel::Result<Response> {
    let Some(user) = A::user(&request).await? else {
        return Ok(Redirect::to(laravel::url::to("/login")).into_response());
    };
    if !A::can_access(&user).await? {
        return Err(laravel::abort(403));
    }
    let http = Http::new(request);
    let topbar = livewire::mount::<Topbar<A>, (R, Chrome<A>)>(&http, Topbar::default(), Map::new(), None).await?;
    let sidebar = livewire::mount::<Sidebar<A>, R>(&http, Sidebar::default(), Map::new(), None).await?;
    let page = livewire::mount::<P, R>(&http, component, params, None).await?;
    if let Some(url) = page.redirect {
        return Ok(Redirect::to(url).into_response());
    }
    let notifications = livewire::mount::<Notifications, R>(&http, Notifications::default(), Map::new(), None).await?;
    let panel = A::panel();
    let context = json!({
        "base": laravel::url::to(""),
        "title": title,
        "brand": panel.brand,
        "theme_css": panel.theme_css,
        "topbar": topbar.html,
        "sidebar": sidebar.html,
        "page": page.html,
        "notifications": notifications.html,
        "livewire_script": crate::panel::livewire_script(panel),
    });
    Ok(laravel::view::view("filament.layout", context).into_response())
}

pub struct FilamentServiceProvider;

impl ServiceProvider for FilamentServiceProvider {
    fn register(&self, app: &mut Registrar) {
        crate::panel::set_key(app.config().app.key.clone().unwrap_or_default());
    }
}
