use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::view::View;
use livewire::{Records, Synthetic};

use crate::classes::{PriceClass, PriceClassPriceAndCurrency};
use crate::enums::InvoiceTransactionStatus;
use crate::models::{Currency, Invoice};

livewire::enums!(InvoiceTransactionStatus => "App\\Enums\\InvoiceTransactionStatus");

#[derive(Default, livewire::State)]
#[livewire(name = "probe.synths")]
pub struct Synths {
    pub total: Option<Synthetic<PriceClass>>,
    pub free: Option<Synthetic<PriceClass>>,
    pub when: Option<laravel::time::Timestamp>,
    pub due: Option<laravel::time::civil::Date>,
    pub invoices: Records<Invoice>,
    pub none: Records<Invoice>,
    pub status: Option<InvoiceTransactionStatus>,
    pub maybe: Option<InvoiceTransactionStatus>,
}

#[livewire::component]
impl Synths {
    async fn mount(&mut self) -> laravel::Result<()> {
        let usd = Currency::find("USD".to_owned()).await?;
        let paid = PriceClassPriceAndCurrency {
            currency: usd.clone(),
            price: Some("12.5".parse().unwrap_or_default()),
            setup_fee: Some(Decimal::from(2)),
            tax: None,
        };
        self.total = Some(PriceClass::new(Some(&paid), false, false, false, None, None).await?.into());
        let free = PriceClassPriceAndCurrency { currency: usd, ..Default::default() };
        self.free = Some(PriceClass::new(Some(&free), true, false, false, None, None).await?.into());
        let invoice = Invoice::find(1u64).await?.or_abort(404)?;
        self.when = invoice.created_at;
        self.due = invoice.due_at;
        let mut invoices = Vec::new();
        for id in [3u64, 2, 1] {
            invoices.extend(Invoice::find(id).await?);
        }
        self.invoices = Records::new(invoices);
        self.none = Records::default();
        self.status = Some(InvoiceTransactionStatus::Processing);
        Ok(())
    }

    pub fn later(&mut self) {
        use laravel::time::ToSpan;
        self.when = self.when.and_then(|when| when.checked_add(51.hours()).ok());
        self.status = Some(InvoiceTransactionStatus::Succeeded);
        self.maybe = Some(InvoiceTransactionStatus::Failed);
        self.invoices.retain(|invoice| invoice.id != 2);
    }

    pub fn discount(&mut self) {
        if let Some(total) = &mut self.total {
            total.set_discount("1.5".parse().unwrap_or_default());
        }
    }

    fn render(&self) -> View {
        let total = self.total.as_deref().cloned().expect("mounted");
        let discount = crate::support::number_string(&total.discount);
        let when = self.when.map(|w| w.strftime("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
        let due = self.due.map(|d| d.strftime("%Y-%m-%d").to_string()).unwrap_or_default();
        let invoices: String = self.invoices.iter().map(|i| format!("{};", i.number.clone().unwrap_or_default())).collect();
        view(
            "probe.synths",
            data! {
                total => total.to_string(),
                price => &total.formatted.price,
                setup => if total.has_setup_fee { "setup" } else { "nosetup" },
                discount,
                free => self.free.as_ref().map(ToString::to_string).unwrap_or_default(),
                when,
                due,
                invoices,
                empty => self.none.len(),
                status => self.status.map(|s| s.value()).unwrap_or_default(),
                maybe => self.maybe.map(|s| s.value()).unwrap_or("none"),
            },
        )
    }
}
