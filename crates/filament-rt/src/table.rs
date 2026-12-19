use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Asc,
    Desc,
}

#[derive(Debug, Clone)]
pub struct Column {
    pub name: &'static str,
    pub label: &'static str,
    pub sortable: bool,
    pub searchable: bool,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub columns: Vec<Column>,
    pub per_page: u64,
    pub per_page_options: &'static [u64],
    pub record_actions: Vec<RecordAction>,
    pub bulk_actions: Vec<BulkAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkAction {
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordAction {
    Edit,
}

#[derive(Debug, Clone, Default)]
pub struct TableQuery {
    pub search: String,
    pub sort: Option<(String, Direction)>,
    pub page: u64,
    pub per_page: u64,
}

impl TableQuery {
    pub fn pattern(&self) -> Option<String> {
        let search = self.search.trim();
        (!search.is_empty()).then(|| format!("%{}%", search.to_lowercase()))
    }

    pub fn sorted(&self, column: &str) -> Option<Direction> {
        self.sort.as_ref().filter(|(c, _)| c == column).map(|(_, d)| *d)
    }
}

pub struct Records<R> {
    pub items: Vec<R>,
    pub total: u64,
}

pub fn parse_sort(sort: Option<&str>) -> Option<(String, Direction)> {
    let (column, direction) = sort?.split_once(':')?;
    let direction = match direction {
        "asc" => Direction::Asc,
        "desc" => Direction::Desc,
        _ => return None,
    };
    Some((column.to_owned(), direction))
}

#[derive(Debug, Serialize)]
pub struct Pager {
    pub page: u64,
    pub last_page: u64,
    pub first: u64,
    pub last: u64,
    pub total: u64,
    pub options: &'static [u64],
    pub items: Vec<u64>,
}

impl Pager {
    pub fn new(page: u64, per_page: u64, total: u64, count: u64, options: &'static [u64]) -> Self {
        let last_page = total.div_ceil(per_page.max(1)).max(1);
        let (first, last) = if count == 0 { (0, 0) } else { ((page - 1) * per_page + 1, (page - 1) * per_page + count) };
        Pager { page, last_page, first, last, total, options, items: window(page, last_page) }
    }
}

fn window(page: u64, last: u64) -> Vec<u64> {
    let each_side = 3;
    if last < each_side * 2 + 8 {
        return (1..=last).collect();
    }
    let window = each_side * 2;
    let mut out = Vec::new();
    if page <= window {
        out.extend(1..=window + 2);
        out.extend([0, last - 1, last]);
    } else if page > last - window {
        out.extend([1, 2, 0]);
        out.extend(last - (window + 2)..=last);
    } else {
        out.extend([1, 2, 0]);
        out.extend(page - each_side..=page + each_side);
        out.extend([0, last - 1, last]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_like_laravel() {
        assert_eq!(window(1, 2), vec![1, 2]);
        assert_eq!(window(10, 30), vec![1, 2, 0, 7, 8, 9, 10, 11, 12, 13, 0, 29, 30]);
        assert_eq!(parse_sort(Some("name:desc")), Some(("name".to_owned(), Direction::Desc)));
    }
}
