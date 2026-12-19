use laravel::prelude::*;
use laravel::view::View;
use livewire::Cx;

#[derive(livewire::State)]
#[livewire(name = "probe.memo")]
pub struct Memo {
    pub calls: i64,
    pub base: i64,
}

impl Default for Memo {
    fn default() -> Self {
        Self { calls: 0, base: 1 }
    }
}

#[livewire::component]
impl Memo {
    #[computed]
    fn doubled(&mut self) -> i64 {
        self.calls += 1;
        self.base * 2
    }

    pub async fn bump(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        self.base += 1;
        let before = *self.doubled(cx).await?;
        cx.forget("doubled");
        self.base += before;
        Ok(())
    }

    pub async fn peek(&mut self, cx: &mut Cx<'_>) -> laravel::Result<i64> {
        Ok(*self.doubled(cx).await? + *self.doubled(cx).await?)
    }

    async fn render(&mut self, cx: &mut Cx<'_>) -> laravel::Result<View> {
        let doubled = *self.doubled(cx).await?;
        Ok(view("probe.memo", data! { doubled, base => self.base }))
    }
}
