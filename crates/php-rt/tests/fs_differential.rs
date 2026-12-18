#[path = "fs_differential/harness.rs"]
mod harness;
#[path = "fs_differential/streams.rs"]
mod streams;
#[path = "fs_differential/files.rs"]
mod files;
#[path = "fs_differential/classes.rs"]
mod classes;
#[path = "fs_differential/spl.rs"]
mod spl;

pub fn prepare_environment() {
    php_rt::fs::sys::umask(Some(0o022));
    classes::register();
}

#[test]
fn stream_functions_match_php() {
    harness::compare("streams", streams::cases(), "");
}

#[test]
fn filesystem_functions_match_php() {
    harness::compare("files", files::cases(), "");
}

#[test]
fn spl_classes_match_php() {
    harness::compare("spl", spl::cases(), classes::PHP_CLASSES);
}
