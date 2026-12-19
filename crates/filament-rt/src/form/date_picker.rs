use laravel::time::{Dates, Timestamp, civil};
use serde_json::{Value, json};

pub(super) fn view(time: bool, view: &mut Value) {
    view["input_type"] = json!(if time { "datetime-local" } else { "date" });
}

pub fn date_state(value: &Timestamp, time: bool) -> String {
    value.format(if time { "%Y-%m-%d %H:%M:%S" } else { "%Y-%m-%d" })
}

pub fn date_value(state: &Option<String>) -> Option<Timestamp> {
    let text = state.as_deref()?.trim();
    if text.is_empty() {
        return None;
    }
    let civil = match text.parse::<civil::DateTime>() {
        Ok(datetime) => datetime,
        Err(_) => text.parse::<civil::Date>().ok()?.to_datetime(civil::Time::midnight()),
    };
    format!("{civil}Z").parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_native_date_states() {
        let stamp = date_value(&Some("2026-01-01".into())).expect("date");
        assert_eq!(date_state(&stamp, false), "2026-01-01");
        assert_eq!(date_state(&stamp, true), "2026-01-01 00:00:00");
        assert_eq!(date_value(&Some(String::new())), None);
        assert_eq!(date_value(&Some("nope".into())), None);
    }
}
