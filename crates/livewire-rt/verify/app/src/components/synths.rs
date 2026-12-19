use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::view::View;
use livewire::{Records, Synth, Synthetic};
use serde_json::{Map, Value, json};

use crate::classes::{PriceClass, PriceClassFormatted, PriceClassPriceAndCurrency};
use crate::enums::InvoiceTransactionStatus;
use crate::models::{Currency, Invoice};

livewire::enums!(InvoiceTransactionStatus => "App\\Enums\\InvoiceTransactionStatus");

fn number(value: &Decimal) -> Value {
    let text = value.to_string();
    text.parse::<i64>().map(Value::from).or_else(|_| text.parse::<f64>().map(|f| json!(f))).unwrap_or(Value::Null)
}

fn decimal(value: &Value) -> Decimal {
    match value {
        Value::Number(n) => n.to_string().parse().unwrap_or_default(),
        Value::String(s) => s.parse().unwrap_or_default(),
        _ => Decimal::from(0),
    }
}

impl Synth for PriceClass {
    const KEY: &'static str = "price";

    fn dehydrate_synth(&self) -> (Value, Map<String, Value>) {
        let f = &self.formatted;
        let (setup_fee, has_setup_fee, is_free, dont_show, original_price, original_setup_fee, formatted) = if self.is_free {
            let formatted = json!({"price": f.price, "setup_fee": f.setup_fee, "tax": f.tax, "setup_fee_tax": f.setup_fee_tax, "total": f.total, "total_tax": f.total_tax});
            (Value::Null, Value::Null, json!(true), Value::Null, Value::Null, Value::Null, formatted)
        } else {
            let formatted = json!({"total": f.total, "price": f.price, "setup_fee": f.setup_fee, "tax": f.tax, "setup_fee_tax": f.setup_fee_tax, "total_tax": f.total_tax});
            (
                number(&self.setup_fee),
                json!(self.has_setup_fee),
                Value::Null,
                json!(self.dont_show_unavailable_price),
                number(&self.original_price),
                number(&self.original_setup_fee),
                formatted,
            )
        };
        let data = json!({
            "price": number(&self.price),
            "currency": self.currency,
            "setup_fee": setup_fee,
            "has_setup_fee": has_setup_fee,
            "is_free": is_free,
            "dontShowUnavailablePrice": dont_show,
            "tax": number(&self.tax),
            "setup_fee_tax": number(&self.setup_fee_tax),
            "discount": number(&self.discount),
            "original_price": original_price,
            "original_setup_fee": original_setup_fee,
            "formatted": formatted,
        });
        (data, Map::new())
    }

    async fn hydrate_synth(data: Value, _meta: Map<String, Value>) -> laravel::Result<Self> {
        let currency = match data["currency"]["code"].as_str() {
            Some(code) => Currency::find(code.to_owned()).await?,
            None => None,
        };
        let mut price = PriceClass {
            price: decimal(&data["price"]),
            currency,
            setup_fee: decimal(&data["setup_fee"]),
            has_setup_fee: false,
            is_free: data["is_free"].as_bool().unwrap_or(false),
            dont_show_unavailable_price: data["dontShowUnavailablePrice"].as_bool().unwrap_or(false),
            formatted: PriceClassFormatted::default(),
            tax: decimal(&data["tax"]),
            setup_fee_tax: decimal(&data["setup_fee_tax"]),
            discount: decimal(&data["discount"]),
            original_price: decimal(&data["original_price"]),
            original_setup_fee: decimal(&data["original_setup_fee"]),
        };
        price.has_setup_fee = price.setup_fee > Decimal::from(0);
        price.formatted = PriceClassFormatted {
            total: price.format(price.total()),
            price: price.format(price.price.clone()),
            setup_fee: price.format(price.setup_fee.clone()),
            tax: price.format(price.tax.clone()),
            setup_fee_tax: price.format(price.setup_fee_tax.clone()),
            total_tax: price.format(price.total_tax()),
        };
        Ok(price)
    }
}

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
