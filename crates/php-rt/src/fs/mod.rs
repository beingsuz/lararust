pub mod constants;
pub mod args;
pub mod csv;
pub mod funcs;
pub mod path;
pub mod sys;
pub mod stream;
pub mod spl_file;
pub mod spl_iter;
pub mod spl_dir;

use crate::class::insert_class;
use crate::Error;

pub fn register() {
    spl_iter::register();
    spl_file::register();
    spl_dir::register();
}

pub fn warning(message: impl Into<String>) -> Error {
    Error::of("ErrorException", message)
}

pub fn text(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

pub(crate) fn insert(def: &'static crate::ClassDef) {
    insert_class(def);
}
