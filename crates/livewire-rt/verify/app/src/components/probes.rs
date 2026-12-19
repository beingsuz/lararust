use laravel::prelude::*;
use laravel::validation::Validate;
use laravel::view::View;
use livewire::{Cx, Paginators};
use serde_json::json;

#[derive(livewire::State)]
#[livewire(name = "probe.counter")]
pub struct Counter {
    pub count: i64,
    pub name: String,
    pub items: Vec<String>,
    pub age: Option<i64>,
    pub flag: bool,
    #[livewire(locked)]
    pub locked: String,
    #[livewire(url)]
    pub q: String,
}

impl Default for Counter {
    fn default() -> Self {
        Self { count: 0, name: String::new(), items: Vec::new(), age: None, flag: false, locked: "x".into(), q: String::new() }
    }
}

#[livewire::component]
impl Counter {
    pub fn increment(&mut self) {
        self.count += 1;
    }

    pub fn add(&mut self, item: String) {
        self.items.push(item);
    }

    pub fn rename(&mut self, name: String) -> usize {
        self.name = name;
        self.name.len()
    }

    pub fn notify(&mut self, cx: &mut Cx<'_>) {
        cx.dispatch("notify", (json!({"message": "hi"}),));
    }

    pub fn go(&mut self, cx: &mut Cx<'_>) {
        cx.redirect("/x");
    }

    pub fn nav(&mut self, cx: &mut Cx<'_>) {
        cx.navigate("/y");
    }

    pub fn run_js(&mut self, cx: &mut Cx<'_>) {
        cx.js("alert(1)", ());
    }

    #[on("bump")]
    pub fn bump(&mut self, by: i64) {
        self.count += by;
    }

    fn updated_name(&mut self) {
        self.count += 100;
    }

    fn render(&self) -> View {
        view("probe.counter", data! { count => self.count, name => &self.name, items => &self.items })
    }
}

#[derive(Default, livewire::State, Validate)]
#[livewire(name = "probe.form")]
pub struct Form {
    #[validate(required, email)]
    pub email: String,
    #[validate(required, min_length(3))]
    pub first_name: String,
    pub saved: bool,
}

#[livewire::component]
impl Form {
    pub async fn save(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        cx.validate(&*self).await?;
        if self.email == "taken@example.com" {
            cx.add_error("email", "That email is taken.");
            return Ok(());
        }
        self.saved = true;
        Ok(())
    }

    fn render(&self) -> View {
        view("probe.form", data! { saved => self.saved })
    }
}

#[derive(livewire::State)]
#[livewire(name = "probe.host")]
pub struct Host {
    pub round: i64,
}

impl Default for Host {
    fn default() -> Self {
        Self { round: 1 }
    }
}

#[livewire::component]
impl Host {
    pub fn again(&mut self) {
        self.round += 1;
    }

    fn render(&self) -> View {
        view("probe.host", data! { round => self.round })
    }
}

#[derive(Default, livewire::State)]
#[livewire(name = "probe.child")]
pub struct Child {
    pub label: String,
    pub clicks: i64,
}

#[livewire::component]
impl Child {
    fn mount(&mut self, label: String, start: Option<i64>) {
        self.label = label;
        self.clicks = start.unwrap_or(0);
    }

    pub fn click(&mut self) {
        self.clicks += 1;
    }

    fn render(&self) -> View {
        view("probe.child", data! { label => &self.label, clicks => self.clicks })
    }
}

#[derive(Default, livewire::State)]
#[livewire(name = "probe.pager")]
pub struct Pager {
    #[livewire(pagination)]
    pub paginators: Paginators,
}

#[livewire::component]
impl Pager {
    fn render(&mut self) -> View {
        let page = self.paginators.init("page");
        let rows: Vec<u64> = (1..=35u64).skip(((page - 1) * 10) as usize).take(10).collect();
        view("probe.pager", data! { page, rows })
    }
}

livewire::records!(crate::models::Invoice => "App\\Models\\Invoice");

#[derive(Default, livewire::State)]
#[livewire(name = "probe.record")]
pub struct Record {
    #[livewire(locked)]
    pub invoice: livewire::Record<crate::models::Invoice>,
    pub hits: i64,
}

#[livewire::component]
impl Record {
    async fn mount(&mut self) -> laravel::Result<()> {
        let invoice = crate::models::Invoice::find(1u64).await?.or_abort(404)?;
        self.invoice = livewire::Record::new(invoice);
        Ok(())
    }

    pub fn hit(&mut self) {
        self.hits += 1;
    }

    fn render(&self) -> View {
        let number = self.invoice.get().and_then(|invoice| invoice.number.clone()).unwrap_or_default();
        view("probe.record", data! { number, hits => self.hits })
    }
}

#[derive(Default, livewire::State)]
#[livewire(name = "probe.widgets")]
pub struct Widgets {}

#[livewire::component]
impl Widgets {
    fn render(&self) -> View {
        view("probe.widgets", ())
    }
}
