use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result};

use super::lower::Gap;

#[derive(Debug, Default)]
pub struct Collector {
    generated: BTreeSet<String>,
    skipped: BTreeMap<String, String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Comparison {
    pub lost: Vec<(String, Option<String>)>,
    pub new: Vec<String>,
}

impl Collector {
    pub fn generated(&mut self, kind: &str, name: &str) {
        self.generated.insert(format!("{kind} {name}"));
    }

    pub fn skipped(&mut self, kind: &str, name: &str, gap: &Gap) {
        self.skipped.insert(format!("{kind} {name}"), format!("{}: {}", gap.category(), gap.detail()));
    }

    pub fn render(&self) -> String {
        self.generated.iter().map(|line| format!("{line}\n")).collect()
    }

    pub fn counts(&self) -> BTreeMap<&str, usize> {
        let mut counts = BTreeMap::new();
        for line in &self.generated {
            *counts.entry(line.split(' ').next().unwrap_or_default()).or_default() += 1;
        }
        counts
    }

    pub fn compare(&self, expected: &str) -> Comparison {
        let wanted: BTreeSet<&str> = expected.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        let lost = wanted
            .iter()
            .filter(|line| !self.generated.contains(**line))
            .map(|line| ((*line).to_owned(), self.skipped.get(*line).cloned()))
            .collect();
        let new = self.generated.iter().filter(|line| !wanted.contains(line.as_str())).cloned().collect();
        Comparison { lost, new }
    }

    pub fn models(&mut self, report: &super::Report) {
        let kind = |unit: &str| match report.dirs.get(unit).map(String::as_str) {
            Some("app/Listeners") => "listener",
            Some("app/Jobs") => "job",
            _ => "method",
        };
        for (unit, method, ..) in &report.emitted {
            self.generated(kind(unit), &format!("{unit}::{method}"));
        }
        for (unit, method, _) in &report.hooks {
            self.generated("hook", &format!("{unit}::{method}"));
        }
        for (unit, method, gap) in &report.skipped {
            self.skipped(kind(unit), &format!("{unit}::{method}"), gap);
        }
    }

    pub fn api(&mut self, report: &super::http::Report) {
        for route in &report.routes {
            match &route.result {
                Ok(_) => self.generated("api", &route.key),
                Err(gap) => self.skipped("api", &route.key, gap),
            }
        }
    }

    pub fn views(&mut self, report: &super::views::Report) {
        for root in &report.roots {
            match &root.result {
                Ok(_) => self.generated("view", &root.view),
                Err(gap) => self.skipped("view", &root.view, gap),
            }
        }
        for (name, result) in &report.sends {
            match result {
                Ok(_) => self.generated("notification", name),
                Err(gap) => self.skipped("notification", name, gap),
            }
        }
    }

    pub fn livewire(&mut self, report: &super::livewire::Report) {
        for outcome in &report.outcomes {
            match &outcome.result {
                Ok(done) => {
                    self.generated("livewire", &outcome.name);
                    if matches!(done.route, Some(Ok(_))) {
                        self.generated("livewire-route", &outcome.name);
                    }
                }
                Err(gap) => self.skipped("livewire", &outcome.name, gap),
            }
        }
    }

    pub fn filament(&mut self, report: &super::filament::Report) {
        for outcome in &report.outcomes {
            match &outcome.result {
                Ok(_) => self.generated("filament", &outcome.class),
                Err(gap) => self.skipped("filament", &outcome.class, gap),
            }
        }
    }
}

pub fn check(collector: &Collector, expect: Option<&Path>, write: Option<&Path>) -> Result<()> {
    let expected = expect.map(|path| std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))).transpose()?;
    if let Some(path) = write {
        std::fs::write(path, collector.render()).with_context(|| format!("writing {}", path.display()))?;
        let counts: Vec<String> = collector.counts().iter().map(|(kind, n)| format!("{kind} {n}")).collect();
        println!("\n== manifest\nwrote {} items to {} ({})", collector.generated.len(), path.display(), counts.join(", "));
    }
    let Some(expected) = expected else { return Ok(()) };
    let comparison = collector.compare(&expected);
    println!("\n== expect");
    for (line, reason) in &comparison.lost {
        println!("LOST {line}: {}", reason.as_deref().unwrap_or("no longer generated"));
    }
    for line in &comparison.new {
        println!("NEW {line}");
    }
    if !comparison.new.is_empty() {
        println!("{} new items not in the manifest; refresh it with --write-expect", comparison.new.len());
    }
    if comparison.lost.is_empty() {
        println!("manifest holds: {} items still generated", collector.generated.len() - comparison.new.len());
        return Ok(());
    }
    anyhow::bail!("{} items from the manifest are no longer generated natively", comparison.lost.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collector(lines: &[&str]) -> Collector {
        let mut collector = Collector::default();
        for line in lines {
            let (kind, name) = line.split_once(' ').unwrap();
            collector.generated(kind, name);
        }
        collector
    }

    #[test]
    fn unchanged() {
        let comparison = collector(&["livewire a", "api GET x"]).compare("api GET x\nlivewire a\n");
        assert_eq!(comparison, Comparison::default());
    }

    #[test]
    fn lost_carries_skip_reason() {
        let mut collector = collector(&["livewire a"]);
        collector.skipped.insert("livewire b".into(), "why".into());
        let comparison = collector.compare("livewire a\nlivewire b\nlivewire c\n");
        assert_eq!(comparison.lost, vec![("livewire b".to_owned(), Some("why".to_owned())), ("livewire c".to_owned(), None)]);
        assert!(comparison.new.is_empty());
    }

    #[test]
    fn new_items_listed() {
        let comparison = collector(&["livewire a", "view v"]).compare("livewire a\n");
        assert!(comparison.lost.is_empty());
        assert_eq!(comparison.new, vec!["view v".to_owned()]);
    }

    #[test]
    fn blank_lines_and_padding_ignored() {
        let comparison = collector(&["livewire a"]).compare("\n  livewire a  \n\n\n");
        assert_eq!(comparison, Comparison::default());
    }

    #[test]
    fn unknown_kind_is_lost() {
        let comparison = collector(&["livewire a"]).compare("livewire a\nmystery thing\n");
        assert_eq!(comparison.lost, vec![("mystery thing".to_owned(), None)]);
    }

    #[test]
    fn render_is_sorted_and_counts_by_kind() {
        let collector = collector(&["view z", "api b", "api a"]);
        assert_eq!(collector.render(), "api a\napi b\nview z\n");
        assert_eq!(collector.counts().get("api"), Some(&2));
    }
}
