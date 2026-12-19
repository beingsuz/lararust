use laravel::prelude::*;
use laravel::view::View;
use livewire::Cx;

#[derive(Default, livewire::State)]
#[livewire(name = "probe.download")]
pub struct Download {
    pub count: i64,
}

#[livewire::component]
impl Download {
    pub fn pdf(&mut self, cx: &mut Cx<'_>) {
        self.count += 1;
        cx.download("invoice-LW-1.pdf", format!("%PDF-1.4 probe {}", self.count));
    }

    pub fn csv(&mut self, cx: &mut Cx<'_>) {
        cx.download_as("report.csv", "a,b\n1,2\n", "text/csv");
    }

    pub async fn accented(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        let response = laravel::axum::http::Response::builder()
            .header("content-disposition", "attachment; filename=\"resume final.txt\"; filename*=utf-8''r%C3%A9sum%C3%A9%20final.txt")
            .body(laravel::axum::body::Body::from("café"))
            .map_err(|e| laravel::abort_with(500, e.to_string()))?;
        cx.download_response(Response::from_http(response)).await
    }

    fn render(&self) -> View {
        view("probe.download", data! { count => self.count })
    }
}
