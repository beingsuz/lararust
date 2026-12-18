pub fn lookup(name: &str) -> Option<i64> {
    Some(match name {
        "FILE_USE_INCLUDE_PATH" => 1,
        "FILE_IGNORE_NEW_LINES" => 2,
        "FILE_SKIP_EMPTY_LINES" => 4,
        "FILE_APPEND" => 8,
        "FILE_NO_DEFAULT_CONTEXT" => 16,
        "LOCK_SH" => 1,
        "LOCK_EX" => 2,
        "LOCK_UN" => 3,
        "LOCK_NB" => 4,
        "SEEK_SET" => 0,
        "SEEK_CUR" => 1,
        "SEEK_END" => 2,
        "GLOB_ERR" => 1,
        "GLOB_MARK" => 2,
        "GLOB_NOSORT" => 4,
        "GLOB_NOCHECK" => 16,
        "GLOB_NOESCAPE" => 64,
        "GLOB_BRACE" => 1024,
        "GLOB_ONLYDIR" => 8192,
        "GLOB_AVAILABLE_FLAGS" => 9303,
        "PATHINFO_DIRNAME" => 1,
        "PATHINFO_BASENAME" => 2,
        "PATHINFO_EXTENSION" => 4,
        "PATHINFO_FILENAME" => 8,
        "PATHINFO_ALL" => 15,
        "FNM_PATHNAME" => 1,
        "FNM_NOESCAPE" => 2,
        "FNM_PERIOD" => 4,
        "FNM_CASEFOLD" => 16,
        "SCANDIR_SORT_ASCENDING" => 0,
        "SCANDIR_SORT_DESCENDING" => 1,
        "SCANDIR_SORT_NONE" => 2,
        "STREAM_USE_PATH" => 1,
        "STREAM_REPORT_ERRORS" => 8,
        "PHP_MAXPATHLEN" => 4096,
        _ => return None,
    })
}

pub fn class_constant(class: &str, name: &str) -> Option<i64> {
    let class = class.to_ascii_lowercase();
    let filesystem = matches!(
        class.as_str(),
        "filesystemiterator" | "recursivedirectoryiterator" | "globiterator"
    );
    if filesystem {
        return Some(match name {
            "CURRENT_MODE_MASK" => 240,
            "CURRENT_AS_PATHNAME" => 32,
            "CURRENT_AS_FILEINFO" => 0,
            "CURRENT_AS_SELF" => 16,
            "KEY_MODE_MASK" => 3840,
            "KEY_AS_PATHNAME" => 0,
            "FOLLOW_SYMLINKS" => 16384,
            "KEY_AS_FILENAME" => 256,
            "NEW_CURRENT_AND_KEY" => 256,
            "OTHER_MODE_MASK" => 28672,
            "SKIP_DOTS" => 4096,
            "UNIX_PATHS" => 8192,
            _ => return None,
        });
    }
    match (class.as_str(), name) {
        ("splfileobject" | "spltempfileobject", "DROP_NEW_LINE") => Some(1),
        ("splfileobject" | "spltempfileobject", "READ_AHEAD") => Some(2),
        ("splfileobject" | "spltempfileobject", "SKIP_EMPTY") => Some(4),
        ("splfileobject" | "spltempfileobject", "READ_CSV") => Some(8),
        ("recursiveiteratoriterator", "LEAVES_ONLY") => Some(0),
        ("recursiveiteratoriterator", "SELF_FIRST") => Some(1),
        ("recursiveiteratoriterator", "CHILD_FIRST") => Some(2),
        ("recursiveiteratoriterator", "CATCH_GET_CHILD") => Some(16),
        ("cachingiterator" | "recursivecachingiterator", "CALL_TOSTRING") => Some(1),
        ("cachingiterator" | "recursivecachingiterator", "CATCH_GET_CHILD") => Some(16),
        ("cachingiterator" | "recursivecachingiterator", "TOSTRING_USE_KEY") => Some(2),
        ("cachingiterator" | "recursivecachingiterator", "TOSTRING_USE_CURRENT") => Some(4),
        ("cachingiterator" | "recursivecachingiterator", "TOSTRING_USE_INNER") => Some(8),
        ("cachingiterator" | "recursivecachingiterator", "FULL_CACHE") => Some(256),
        _ => None,
    }
}
