use indexmap::IndexMap;
use serde::Serialize;
use serde_json::Value;

use crate::wire::{Wire, WireError};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Paginators(IndexMap<String, u64>);

impl Paginators {
    pub fn page(&self, name: &str) -> u64 {
        self.0.get(name).copied().unwrap_or(1)
    }

    pub fn init(&mut self, name: &str) -> u64 {
        *self.0.entry(name.to_owned()).or_insert(1)
    }

    pub fn set(&mut self, name: &str, page: u64) {
        self.0.insert(name.to_owned(), page.max(1));
    }

    pub fn call(&mut self, method: &str, params: &[Value]) -> Option<()> {
        let name = |index: usize| params.get(index).and_then(Value::as_str).unwrap_or("page").to_owned();
        let number = |value: Option<&Value>| match value {
            Some(Value::Number(n)) => n.as_u64().or_else(|| n.as_i64().map(|i| i.max(1) as u64)),
            Some(Value::String(s)) => s.parse().ok(),
            _ => None,
        };
        match method {
            "nextPage" => {
                let name = name(0);
                let page = self.page(&name) + 1;
                self.set(&name, page);
            }
            "previousPage" => {
                let name = name(0);
                let page = self.page(&name).saturating_sub(1);
                self.set(&name, page);
            }
            "gotoPage" | "setPage" => {
                let name = name(1);
                self.set(&name, number(params.first()).unwrap_or(1));
            }
            "resetPage" => {
                let name = name(0);
                self.set(&name, 1);
            }
            _ => return None,
        }
        Some(())
    }
}

impl Wire for Paginators {
    fn dehydrate(&self) -> Value {
        self.0.dehydrate()
    }

    fn hydrate(value: Value) -> Result<Self, WireError> {
        IndexMap::hydrate(value).map(Self)
    }

    fn from_plain(value: Value) -> Result<Self, WireError> {
        IndexMap::from_plain(value).map(Self)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Element {
    Pages(Vec<u64>),
    Dots(&'static str),
}

#[derive(Debug, Clone, Serialize)]
pub struct Links {
    pub current_page: u64,
    pub last_page: u64,
    pub total: u64,
    pub per_page: u64,
    pub has_pages: bool,
    pub on_first_page: bool,
    pub on_last_page: bool,
    pub elements: Vec<Element>,
}

impl Links {
    pub fn new(current_page: u64, per_page: u64, total: u64) -> Self {
        let last_page = total.div_ceil(per_page.max(1)).max(1);
        Self {
            current_page,
            last_page,
            total,
            per_page,
            has_pages: current_page != 1 || current_page < last_page,
            on_first_page: current_page <= 1,
            on_last_page: current_page >= last_page,
            elements: window(current_page, last_page, 3),
        }
    }
}

fn window(current: u64, last: u64, each_side: u64) -> Vec<Element> {
    let range = |from: u64, to: u64| Element::Pages((from..=to).collect());
    if last < each_side * 2 + 8 {
        return vec![range(1, last)];
    }
    let window = each_side + 4;
    let (first, slider, end) = if current <= window {
        (Some(range(1, window + each_side)), None, Some(range(last - 1, last)))
    } else if current > last - window {
        (Some(range(1, 2)), None, Some(range(last - (window + (each_side - 1)), last)))
    } else {
        (Some(range(1, 2)), Some(range(current - each_side, current + each_side)), Some(range(last - 1, last)))
    };
    let mut elements: Vec<Element> = first.into_iter().collect();
    elements.push(Element::Dots("..."));
    if let Some(slider) = slider {
        elements.push(slider);
        elements.push(Element::Dots("..."));
    }
    elements.extend(end);
    elements
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn calls_move_between_pages() {
        let mut paginators = Paginators::default();
        paginators.call("nextPage", &[]).unwrap();
        paginators.call("gotoPage", &[json!(5)]).unwrap();
        paginators.call("previousPage", &[json!("page")]).unwrap();
        assert_eq!(paginators.page("page"), 4);
        assert_eq!(paginators.dehydrate(), json!([{"page": 4}, {"s": "arr"}]));
    }

    #[test]
    fn short_lists_have_a_single_window() {
        let links = Links::new(2, 10, 35);
        assert_eq!(links.last_page, 4);
        assert_eq!(serde_json::to_value(&links.elements).unwrap(), json!([[1, 2, 3, 4]]));
    }
}
