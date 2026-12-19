use serde_json::{Value, json};

use super::Node;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Columns {
    pub sm: Option<u8>,
    pub md: Option<u8>,
    pub lg: Option<u8>,
}

impl Columns {
    pub fn lg(columns: u8) -> Self {
        Columns { lg: Some(columns), ..Columns::default() }
    }

    pub fn grid(&self) -> Value {
        let breakpoints: Vec<(&str, u8)> = [("sm", self.sm), ("md", self.md), ("lg", self.lg)].into_iter().filter_map(|(name, columns)| columns.map(|c| (name, c))).collect();
        let classes: String = breakpoints.iter().map(|(name, _)| format!(" {name}:fi-grid-cols")).collect();
        let style: String = breakpoints.iter().map(|(name, columns)| format!("--cols-{name}: repeat({columns}, minmax(0, 1fr)); ")).collect();
        json!({"classes": classes, "style": format!("{style}--cols-default: repeat(1, minmax(0, 1fr));")})
    }
}

#[derive(Debug, Clone)]
pub struct Section {
    pub heading: Option<&'static str>,
    pub description: Option<&'static str>,
    pub columns: Columns,
    pub span_full: bool,
    pub collapsible: bool,
    pub children: Vec<Node>,
}

impl Section {
    pub fn new(heading: &'static str) -> Self {
        Section { heading: Some(heading), description: None, columns: Columns::default(), span_full: false, collapsible: false, children: Vec::new() }
    }

    pub fn untitled() -> Self {
        Section { heading: None, ..Section::new("") }
    }

    pub fn description(mut self, description: &'static str) -> Self {
        self.description = Some(description);
        self
    }

    pub fn columns(mut self, columns: Columns) -> Self {
        self.columns = columns;
        self
    }

    pub fn span_full(mut self) -> Self {
        self.span_full = true;
        self
    }

    pub fn collapsible(mut self) -> Self {
        self.collapsible = true;
        self
    }

    pub fn children(mut self, children: Vec<Node>) -> Self {
        self.children = children;
        self
    }

    pub fn key(&self) -> String {
        let mut slug = String::new();
        for c in self.heading.unwrap_or_default().chars().flat_map(char::to_lowercase) {
            if c.is_alphanumeric() {
                slug.push(c);
            } else if !slug.is_empty() && !slug.ends_with('-') {
                slug.push('-');
            }
        }
        format!("form.{}::data::section", slug.trim_end_matches('-'))
    }

    pub fn view(&self, children: Vec<Value>) -> Value {
        json!({
            "kind": "section",
            "key": self.key(),
            "heading": self.heading,
            "description": self.description,
            "grid": self.columns.grid(),
            "span_full": self.span_full,
            "collapsible": self.collapsible,
            "children": children,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_sections_by_their_heading_slug() {
        assert_eq!(Section::new("Email Template").key(), "form.email-template::data::section");
        assert_eq!(Section::new("In-App Notification (push)").key(), "form.in-app-notification-push::data::section");
        assert_eq!(Section::untitled().heading, None);
        assert_eq!(Columns::lg(2).grid()["style"], "--cols-lg: repeat(2, minmax(0, 1fr)); --cols-default: repeat(1, minmax(0, 1fr));");
    }
}
