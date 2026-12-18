#[path = "fs_differential/harness.rs"]
mod harness;
#[path = "fs_differential/streams.rs"]
mod streams;
#[path = "fs_differential/files.rs"]
mod files;

pub fn prepare_environment() {
    php_rt::fs::sys::umask(Some(0o022));
}

#[test]
fn stream_functions_match_php() {
    harness::compare("streams", streams::cases(), "");
}

#[test]
fn filesystem_functions_match_php() {
    harness::compare("files", files::cases(), "");
}
