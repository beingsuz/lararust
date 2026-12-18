pub const KNOWN: &[&str] = &[
    "a", "abbr", "acronym", "address", "applet", "area", "b", "base", "basefont", "bdo", "big", "blockquote", "body", "br",
    "button", "caption", "center", "cite", "code", "col", "colgroup", "dd", "del", "dfn", "dir", "div", "dl", "dt", "em",
    "embed", "fieldset", "font", "form", "frame", "frameset", "h1", "h2", "h3", "h4", "h5", "h6", "head", "hr", "html", "i",
    "iframe", "img", "input", "ins", "isindex", "kbd", "label", "legend", "li", "link", "map", "menu", "meta", "noframes",
    "noscript", "object", "ol", "optgroup", "option", "p", "param", "pre", "q", "s", "samp", "script", "select", "small",
    "span", "strike", "strong", "style", "sub", "sup", "table", "tbody", "td", "textarea", "tfoot", "th", "thead", "title",
    "tr", "tt", "u", "ul", "var",
];

pub const EMPTY: &[&str] = &["area", "base", "basefont", "br", "col", "frame", "hr", "img", "input", "isindex", "link", "meta", "param"];

pub const BOOLEAN_ATTRS: &[&str] = &[
    "checked", "compact", "declare", "defer", "disabled", "ismap", "multiple", "nohref", "noresize", "noshade", "nowrap",
    "readonly", "selected",
];

const HEADINGS_ETC: &[&str] = &["address", "dir", "dt", "menu", "p", "pre", "head", "listing", "xmp"];

pub fn is_known(name: &str) -> bool {
    KNOWN.contains(&name)
}

pub fn is_empty(name: &str) -> bool {
    EMPTY.contains(&name)
}

const BLOCK: &[&str] = &[
    "address", "area", "base", "blockquote", "body", "caption", "center", "col", "colgroup", "dd", "dir", "div", "dl", "dt",
    "fieldset", "form", "frame", "frameset", "h1", "h2", "h3", "h4", "h5", "h6", "head", "hr", "html", "isindex", "legend",
    "li", "link", "menu", "meta", "noframes", "noscript", "ol", "optgroup", "option", "p", "param", "pre", "style", "table",
    "tbody", "td", "tfoot", "th", "thead", "title", "tr", "ul",
];

pub fn is_block(name: &str) -> bool {
    BLOCK.contains(&name)
}

pub fn saves_end_tag(name: &str) -> bool {
    name == "li"
}

pub fn closes(new: &str, old: &str) -> bool {
    let list: &[&str] = match new {
        "a" => &["a", "head"],
        "abbr" | "acronym" | "b" | "bdo" | "big" | "br" | "cite" | "code" | "dfn" | "em" | "font" | "i" | "iframe" | "img"
        | "kbd" | "map" | "q" | "s" | "samp" | "small" | "span" | "strike" | "strong" | "sub" | "sup" | "tt" | "u" | "var" => {
            &["head"]
        }
        "address" => &["p", "ul", "head"],
        "blockquote" | "dir" | "div" | "hr" | "listing" | "xmp" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => &["p", "head"],
        "body" => &["head", "title", "style", "script"],
        "frameset" => &["head", "title", "style", "script", "p"],
        "caption" | "title" => &["p"],
        "col" => &["caption", "col", "p"],
        "colgroup" => &["caption", "colgroup", "col", "p"],
        "center" => &["b", "font", "i", "p", "head"],
        "dd" | "dl" => return HEADINGS_ETC.contains(&old),
        "dt" => return old == "dd" || (old != "dt" && HEADINGS_ETC.contains(&old)),
        "fieldset" => &["a", "h1", "h2", "h3", "h4", "h5", "h6", "legend", "p", "pre", "head", "listing", "xmp"],
        "form" => &[
            "address", "dir", "dl", "form", "h1", "h2", "h3", "h4", "h5", "h6", "menu", "ol", "p", "pre", "ul", "head", "listing",
            "xmp",
        ],
        "head" => &["p"],
        "li" => &["address", "dl", "h1", "h2", "h3", "h4", "h5", "h6", "li", "p", "pre", "head", "listing", "xmp"],
        "menu" | "ol" | "pre" => &["p", "ul", "head"],
        "optgroup" | "option" => &["option"],
        "p" => &["b", "big", "h1", "h2", "h3", "h4", "h5", "h6", "i", "p", "s", "small", "strike", "tt", "u", "head"],
        "table" => &["a", "h1", "h2", "h3", "h4", "h5", "h6", "p", "pre", "head", "listing", "xmp"],
        "tbody" | "tfoot" => &["caption", "colgroup", "p", "tbody", "td", "tfoot", "th", "thead", "tr"],
        "td" | "th" => &["a", "b", "font", "i", "p", "span", "td", "th", "u"],
        "thead" => &["caption", "colgroup"],
        "tr" => &["caption", "colgroup", "p", "td", "th", "tr"],
        "ul" => &["address", "dir", "menu", "ol", "p", "pre", "head", "listing", "xmp"],
        _ => &[],
    };
    list.contains(&old)
}

pub fn end_priority(name: &str) -> u32 {
    match name {
        "div" => 150,
        "td" | "th" => 160,
        "tr" => 170,
        "thead" | "tbody" | "tfoot" => 180,
        "table" => 190,
        "head" | "body" => 200,
        "html" => 220,
        _ => 100,
    }
}
