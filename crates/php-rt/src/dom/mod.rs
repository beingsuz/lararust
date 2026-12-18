pub mod entities;
pub mod html;
pub mod html_data;
pub mod serialize;
pub mod tree;
pub mod xml;
pub mod xpath;

pub use tree::{Doc, Kind, Tree, lock};

#[derive(Clone)]
pub struct ParseError {
    pub level: i64,
    pub code: i64,
    pub column: i64,
    pub message: String,
    pub line: i64,
}
