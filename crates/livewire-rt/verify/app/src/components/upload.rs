use laravel::model::create;
use laravel::prelude::*;
use laravel::storage;
use laravel::validation::Validate;
use laravel::view::View;
use livewire::{Cx, Record, TemporaryUpload, UploadRules};

use crate::models::{Ticket, TicketMessage, TicketMessageAttachment};

livewire::records!(crate::models::Ticket => "App\\Models\\Ticket");

#[derive(Validate)]
struct MessageInput {
    #[validate(required, max_length(16000))]
    message: String,
}

#[derive(Default, livewire::State)]
#[livewire(name = "probe.upload")]
pub struct Upload {
    #[livewire(locked)]
    pub ticket: Record<Ticket>,
    pub attachments: Vec<TemporaryUpload>,
    pub message: String,
}

const ATTACHMENTS: UploadRules = UploadRules::new().max_items(10).max_kilobytes(10240);

#[livewire::component]
impl Upload {
    async fn mount(&mut self) -> laravel::Result<()> {
        self.ticket = Record::new(Ticket::find(1u64).await?.or_abort(404)?);
        Ok(())
    }

    pub async fn save(&mut self, cx: &mut Cx<'_>) -> laravel::Result<()> {
        cx.validate_with_uploads(&MessageInput { message: self.message.clone() }, &[("attachments", &self.attachments, ATTACHMENTS)]).await?;
        let ticket = self.ticket.get().or_abort(404)?;
        let message = create!(TicketMessage { ticket_id: ticket.id, user_id: ticket.user_id, message: self.message.clone(), .. }).await?;
        for attachment in &self.attachments {
            let name = format!("{}.{}", laravel::str::ulid(), attachment.client_original_extension());
            let path = attachment.store_as("tickets/uploads", &name).await?;
            create!(TicketMessageAttachment {
                path: path.clone(),
                filename: attachment.client_original_name().to_owned(),
                mime_type: storage::mime_type(&path).await?.unwrap_or_else(|| "application/octet-stream".to_owned()),
                filesize: storage::size(&path).await?,
                ticket_message_id: message.id,
                ..
            })
            .await?;
        }
        self.message.clear();
        self.attachments.clear();
        cx.dispatch("saved", ());
        Ok(())
    }

    async fn render(&self, cx: &mut Cx<'_>) -> laravel::Result<View> {
        let pending: Vec<String> = self
            .attachments
            .iter()
            .map(|a| format!("{} {} {}", a.client_original_name(), a.size(), if a.is_previewable() { "preview" } else { "plain" }))
            .collect();
        let preview = match self.attachments.first() {
            Some(first) if first.is_previewable() => Some(first.temporary_url()?),
            _ => None,
        };
        let ticket_id = self.ticket.key().unwrap_or_default();
        let latest = TicketMessage::query().filter(TicketMessage::ticket_id.eq(ticket_id)).order_by(TicketMessage::id.desc()).first().await?;
        let stored: Vec<String> = match latest {
            Some(latest) => TicketMessageAttachment::query()
                .filter(TicketMessageAttachment::ticket_message_id.eq(latest.id))
                .get()
                .await?
                .into_iter()
                .map(|f| format!("{} {} {}", f.filename, f.mime_type, f.filesize))
                .collect(),
            None => Vec::new(),
        };
        let errors: Vec<&String> = cx.errors().values().flatten().collect();
        let messages = errors.iter().map(|e| e.as_str()).collect::<Vec<_>>().join(" | ");
        Ok(view("probe.upload", data! { pending, preview, stored, messages }))
    }
}
