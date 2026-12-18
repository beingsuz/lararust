use crate::{Array, Result, Value, arg};

pub const TOKENS: &[(&str, i64)] = &[
    ("T_LNUMBER", 260),
    ("T_DNUMBER", 261),
    ("T_STRING", 262),
    ("T_NAME_FULLY_QUALIFIED", 263),
    ("T_NAME_RELATIVE", 264),
    ("T_NAME_QUALIFIED", 265),
    ("T_VARIABLE", 266),
    ("T_INLINE_HTML", 267),
    ("T_ENCAPSED_AND_WHITESPACE", 268),
    ("T_CONSTANT_ENCAPSED_STRING", 269),
    ("T_STRING_VARNAME", 270),
    ("T_NUM_STRING", 271),
    ("T_INCLUDE", 272),
    ("T_INCLUDE_ONCE", 273),
    ("T_EVAL", 274),
    ("T_REQUIRE", 275),
    ("T_REQUIRE_ONCE", 276),
    ("T_LOGICAL_OR", 277),
    ("T_LOGICAL_XOR", 278),
    ("T_LOGICAL_AND", 279),
    ("T_PRINT", 280),
    ("T_YIELD", 281),
    ("T_YIELD_FROM", 282),
    ("T_INSTANCEOF", 283),
    ("T_NEW", 284),
    ("T_CLONE", 285),
    ("T_EXIT", 286),
    ("T_IF", 287),
    ("T_ELSEIF", 288),
    ("T_ELSE", 289),
    ("T_ENDIF", 290),
    ("T_ECHO", 291),
    ("T_DO", 292),
    ("T_WHILE", 293),
    ("T_ENDWHILE", 294),
    ("T_FOR", 295),
    ("T_ENDFOR", 296),
    ("T_FOREACH", 297),
    ("T_ENDFOREACH", 298),
    ("T_DECLARE", 299),
    ("T_ENDDECLARE", 300),
    ("T_AS", 301),
    ("T_SWITCH", 302),
    ("T_ENDSWITCH", 303),
    ("T_CASE", 304),
    ("T_DEFAULT", 305),
    ("T_MATCH", 306),
    ("T_BREAK", 307),
    ("T_CONTINUE", 308),
    ("T_GOTO", 309),
    ("T_FUNCTION", 310),
    ("T_FN", 311),
    ("T_CONST", 312),
    ("T_RETURN", 313),
    ("T_TRY", 314),
    ("T_CATCH", 315),
    ("T_FINALLY", 316),
    ("T_THROW", 317),
    ("T_USE", 318),
    ("T_INSTEADOF", 319),
    ("T_GLOBAL", 320),
    ("T_STATIC", 321),
    ("T_ABSTRACT", 322),
    ("T_FINAL", 323),
    ("T_PRIVATE", 324),
    ("T_PROTECTED", 325),
    ("T_PUBLIC", 326),
    ("T_PRIVATE_SET", 327),
    ("T_PROTECTED_SET", 328),
    ("T_PUBLIC_SET", 329),
    ("T_READONLY", 330),
    ("T_VAR", 331),
    ("T_UNSET", 332),
    ("T_ISSET", 333),
    ("T_EMPTY", 334),
    ("T_HALT_COMPILER", 335),
    ("T_CLASS", 336),
    ("T_TRAIT", 337),
    ("T_INTERFACE", 338),
    ("T_ENUM", 339),
    ("T_EXTENDS", 340),
    ("T_IMPLEMENTS", 341),
    ("T_NAMESPACE", 342),
    ("T_LIST", 343),
    ("T_ARRAY", 344),
    ("T_CALLABLE", 345),
    ("T_LINE", 346),
    ("T_FILE", 347),
    ("T_DIR", 348),
    ("T_CLASS_C", 349),
    ("T_TRAIT_C", 350),
    ("T_METHOD_C", 351),
    ("T_FUNC_C", 352),
    ("T_PROPERTY_C", 353),
    ("T_NS_C", 354),
    ("T_ATTRIBUTE", 355),
    ("T_PLUS_EQUAL", 356),
    ("T_MINUS_EQUAL", 357),
    ("T_MUL_EQUAL", 358),
    ("T_DIV_EQUAL", 359),
    ("T_CONCAT_EQUAL", 360),
    ("T_MOD_EQUAL", 361),
    ("T_AND_EQUAL", 362),
    ("T_OR_EQUAL", 363),
    ("T_XOR_EQUAL", 364),
    ("T_SL_EQUAL", 365),
    ("T_SR_EQUAL", 366),
    ("T_COALESCE_EQUAL", 367),
    ("T_BOOLEAN_OR", 368),
    ("T_BOOLEAN_AND", 369),
    ("T_IS_EQUAL", 370),
    ("T_IS_NOT_EQUAL", 371),
    ("T_IS_IDENTICAL", 372),
    ("T_IS_NOT_IDENTICAL", 373),
    ("T_IS_SMALLER_OR_EQUAL", 374),
    ("T_IS_GREATER_OR_EQUAL", 375),
    ("T_SPACESHIP", 376),
    ("T_SL", 377),
    ("T_SR", 378),
    ("T_INC", 379),
    ("T_DEC", 380),
    ("T_INT_CAST", 381),
    ("T_DOUBLE_CAST", 382),
    ("T_STRING_CAST", 383),
    ("T_ARRAY_CAST", 384),
    ("T_OBJECT_CAST", 385),
    ("T_BOOL_CAST", 386),
    ("T_UNSET_CAST", 387),
    ("T_OBJECT_OPERATOR", 388),
    ("T_NULLSAFE_OBJECT_OPERATOR", 389),
    ("T_DOUBLE_ARROW", 390),
    ("T_COMMENT", 391),
    ("T_DOC_COMMENT", 392),
    ("T_OPEN_TAG", 393),
    ("T_OPEN_TAG_WITH_ECHO", 394),
    ("T_CLOSE_TAG", 395),
    ("T_WHITESPACE", 396),
    ("T_START_HEREDOC", 397),
    ("T_END_HEREDOC", 398),
    ("T_DOLLAR_OPEN_CURLY_BRACES", 399),
    ("T_CURLY_OPEN", 400),
    ("T_DOUBLE_COLON", 401),
    ("T_NS_SEPARATOR", 402),
    ("T_ELLIPSIS", 403),
    ("T_COALESCE", 404),
    ("T_POW", 405),
    ("T_POW_EQUAL", 406),
    ("T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG", 407),
    ("T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG", 408),
    ("T_BAD_CHARACTER", 409),
];

pub fn constant(name: &str) -> Option<i64> {
    match name {
        "T_PAAMAYIM_NEKUDOTAYIM" => Some(401),
        "TOKEN_PARSE" => Some(1),
        _ => TOKENS.iter().find(|(n, _)| *n == name).map(|(_, v)| *v),
    }
}

fn id(name: &str) -> i64 {
    constant(name).unwrap_or(409)
}

pub fn token_name(args: &[Value]) -> Result<Value> {
    let wanted = arg(args, 0).to_int();
    let name = TOKENS.iter().find(|(_, v)| *v == wanted).map(|(n, _)| *n).unwrap_or("UNKNOWN");
    Ok(Value::from(name))
}

enum Token {
    Char(u8),
    Full(i64, Vec<u8>, usize),
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
    out: Vec<Token>,
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

const KEYWORDS: &[(&str, &str)] = &[
    ("abstract", "T_ABSTRACT"), ("and", "T_LOGICAL_AND"), ("array", "T_ARRAY"), ("as", "T_AS"), ("break", "T_BREAK"),
    ("callable", "T_CALLABLE"), ("case", "T_CASE"), ("catch", "T_CATCH"), ("class", "T_CLASS"), ("clone", "T_CLONE"),
    ("const", "T_CONST"), ("continue", "T_CONTINUE"), ("declare", "T_DECLARE"), ("default", "T_DEFAULT"), ("do", "T_DO"),
    ("echo", "T_ECHO"), ("else", "T_ELSE"), ("elseif", "T_ELSEIF"), ("empty", "T_EMPTY"), ("enddeclare", "T_ENDDECLARE"),
    ("endfor", "T_ENDFOR"), ("endforeach", "T_ENDFOREACH"), ("endif", "T_ENDIF"), ("endswitch", "T_ENDSWITCH"),
    ("endwhile", "T_ENDWHILE"), ("eval", "T_EVAL"), ("exit", "T_EXIT"), ("die", "T_EXIT"), ("extends", "T_EXTENDS"),
    ("final", "T_FINAL"), ("finally", "T_FINALLY"), ("fn", "T_FN"), ("for", "T_FOR"), ("foreach", "T_FOREACH"),
    ("function", "T_FUNCTION"), ("global", "T_GLOBAL"), ("goto", "T_GOTO"), ("if", "T_IF"), ("implements", "T_IMPLEMENTS"),
    ("include", "T_INCLUDE"), ("include_once", "T_INCLUDE_ONCE"), ("instanceof", "T_INSTANCEOF"), ("insteadof", "T_INSTEADOF"),
    ("interface", "T_INTERFACE"), ("isset", "T_ISSET"), ("list", "T_LIST"), ("match", "T_MATCH"), ("namespace", "T_NAMESPACE"),
    ("new", "T_NEW"), ("or", "T_LOGICAL_OR"), ("print", "T_PRINT"), ("private", "T_PRIVATE"), ("protected", "T_PROTECTED"),
    ("public", "T_PUBLIC"), ("readonly", "T_READONLY"), ("require", "T_REQUIRE"), ("require_once", "T_REQUIRE_ONCE"),
    ("return", "T_RETURN"), ("static", "T_STATIC"), ("switch", "T_SWITCH"), ("throw", "T_THROW"), ("trait", "T_TRAIT"),
    ("try", "T_TRY"), ("unset", "T_UNSET"), ("use", "T_USE"), ("var", "T_VAR"), ("while", "T_WHILE"), ("xor", "T_LOGICAL_XOR"),
    ("yield", "T_YIELD"), ("__class__", "T_CLASS_C"), ("__dir__", "T_DIR"), ("__file__", "T_FILE"), ("__function__", "T_FUNC_C"),
    ("__line__", "T_LINE"), ("__method__", "T_METHOD_C"), ("__namespace__", "T_NS_C"), ("__trait__", "T_TRAIT_C"),
    ("__property__", "T_PROPERTY_C"), ("__halt_compiler", "T_HALT_COMPILER"),
];

const OPERATORS: &[(&str, &str)] = &[
    ("<<=", "T_SL_EQUAL"), (">>=", "T_SR_EQUAL"), ("**=", "T_POW_EQUAL"), ("...", "T_ELLIPSIS"), ("<=>", "T_SPACESHIP"),
    ("===", "T_IS_IDENTICAL"), ("!==", "T_IS_NOT_IDENTICAL"), ("??=", "T_COALESCE_EQUAL"), ("?->", "T_NULLSAFE_OBJECT_OPERATOR"),
    ("==", "T_IS_EQUAL"), ("!=", "T_IS_NOT_EQUAL"), ("<>", "T_IS_NOT_EQUAL"), ("<=", "T_IS_SMALLER_OR_EQUAL"),
    (">=", "T_IS_GREATER_OR_EQUAL"), ("&&", "T_BOOLEAN_AND"), ("||", "T_BOOLEAN_OR"), ("++", "T_INC"), ("--", "T_DEC"),
    ("+=", "T_PLUS_EQUAL"), ("-=", "T_MINUS_EQUAL"), ("*=", "T_MUL_EQUAL"), ("/=", "T_DIV_EQUAL"), (".=", "T_CONCAT_EQUAL"),
    ("%=", "T_MOD_EQUAL"), ("&=", "T_AND_EQUAL"), ("|=", "T_OR_EQUAL"), ("^=", "T_XOR_EQUAL"), ("->", "T_OBJECT_OPERATOR"),
    ("=>", "T_DOUBLE_ARROW"), ("::", "T_PAAMAYIM_NEKUDOTAYIM"), ("<<", "T_SL"), (">>", "T_SR"), ("??", "T_COALESCE"),
    ("**", "T_POW"),
];

const CASTS: &[(&str, &str)] = &[
    ("int", "T_INT_CAST"), ("integer", "T_INT_CAST"), ("bool", "T_BOOL_CAST"), ("boolean", "T_BOOL_CAST"),
    ("float", "T_DOUBLE_CAST"), ("double", "T_DOUBLE_CAST"), ("real", "T_DOUBLE_CAST"), ("string", "T_STRING_CAST"),
    ("binary", "T_STRING_CAST"), ("array", "T_ARRAY_CAST"), ("object", "T_OBJECT_CAST"), ("unset", "T_UNSET_CAST"),
];

impl<'a> Lexer<'a> {
    fn peek(&self, offset: usize) -> u8 {
        self.src.get(self.pos + offset).copied().unwrap_or(0)
    }

    fn starts(&self, text: &str) -> bool {
        self.src[self.pos..].starts_with(text.as_bytes())
    }

    fn starts_ci(&self, text: &str) -> bool {
        self.src.len() >= self.pos + text.len() && self.src[self.pos..self.pos + text.len()].eq_ignore_ascii_case(text.as_bytes())
    }

    fn emit(&mut self, name: &str, end: usize) {
        let text = self.src[self.pos..end].to_vec();
        let line = self.line;
        self.line += text.iter().filter(|c| **c == b'\n').count();
        self.out.push(Token::Full(id(name), text, line));
        self.pos = end;
    }

    fn char(&mut self) {
        let c = self.src[self.pos];
        if c == b'\n' {
            self.line += 1;
        }
        self.out.push(Token::Char(c));
        self.pos += 1;
    }

    fn last_significant(&self) -> Option<i64> {
        self.out.iter().rev().find_map(|t| match t {
            Token::Full(id, _, _) if [constant("T_WHITESPACE"), constant("T_COMMENT"), constant("T_DOC_COMMENT")].contains(&Some(*id)) => None,
            Token::Full(id, _, _) => Some(*id),
            Token::Char(c) => Some(-(*c as i64)),
        })
    }

    fn inline_html(&mut self) {
        let start = self.pos;
        loop {
            if self.pos >= self.src.len() {
                break;
            }
            if self.starts_ci("<?php") && matches!(self.peek(5), b' ' | b'\t' | b'\n' | b'\r' | 0) || self.starts("<?=") {
                break;
            }
            self.pos += 1;
        }
        if self.pos > start {
            let end = self.pos;
            self.pos = start;
            self.emit("T_INLINE_HTML", end);
        }
        if self.pos >= self.src.len() {
            return;
        }
        if self.starts("<?=") {
            let end = self.pos + 3;
            self.emit("T_OPEN_TAG_WITH_ECHO", end);
        } else {
            let mut end = self.pos + 5;
            if self.src.get(end) == Some(&b'\r') && self.src.get(end + 1) == Some(&b'\n') {
                end += 2;
            } else if end < self.src.len() {
                end += 1;
            }
            self.emit("T_OPEN_TAG", end);
        }
    }

    fn run(&mut self) {
        self.inline_html();
        while self.pos < self.src.len() {
            if self.php_token() {
                self.inline_html();
            }
        }
    }

    fn php_token(&mut self) -> bool {
        let c = self.peek(0);
        if self.starts("?>") {
            let mut end = self.pos + 2;
            if self.src.get(end) == Some(&b'\n') {
                end += 1;
            } else if self.src.get(end) == Some(&b'\r') && self.src.get(end + 1) == Some(&b'\n') {
                end += 2;
            }
            self.emit("T_CLOSE_TAG", end);
            return true;
        }
        if c.is_ascii_whitespace() {
            let mut end = self.pos;
            while end < self.src.len() && self.src[end].is_ascii_whitespace() {
                end += 1;
            }
            self.emit("T_WHITESPACE", end);
            return false;
        }
        if self.starts("#[") {
            let end = self.pos + 2;
            self.emit("T_ATTRIBUTE", end);
            return false;
        }
        if c == b'#' || self.starts("//") {
            let mut end = self.pos;
            while end < self.src.len() && self.src[end] != b'\n' && !self.src[end..].starts_with(b"?>") {
                end += 1;
            }
            self.emit("T_COMMENT", end);
            return false;
        }
        if self.starts("/*") {
            let doc = self.starts("/**") && self.peek(3).is_ascii_whitespace();
            let end = find(self.src, self.pos + 2, b"*/").map_or(self.src.len(), |i| i + 2);
            self.emit(if doc { "T_DOC_COMMENT" } else { "T_COMMENT" }, end);
            return false;
        }
        if c == b'$' && is_ident_start(self.peek(1)) {
            let end = self.ident_end(self.pos + 1);
            self.emit("T_VARIABLE", end);
            return false;
        }
        if c == b'\'' || (matches!(c, b'b' | b'B') && self.peek(1) == b'\'') {
            let start = if c == b'\'' { self.pos + 1 } else { self.pos + 2 };
            let end = self.single_quoted_end(start);
            self.emit("T_CONSTANT_ENCAPSED_STRING", end);
            return false;
        }
        if c == b'"' || (matches!(c, b'b' | b'B') && self.peek(1) == b'"') {
            self.double_quoted(c != b'"');
            return false;
        }
        if self.starts("<<<") {
            if self.heredoc() {
                return false;
            }
        }
        if c.is_ascii_digit() || (c == b'.' && self.peek(1).is_ascii_digit()) {
            self.number();
            return false;
        }
        if c == b'(' {
            if let Some((end, name)) = self.cast() {
                self.emit(name, end);
                return false;
            }
        }
        if c == b'\\' && is_ident_start(self.peek(1)) {
            let end = self.name_end(self.pos + 1);
            self.emit("T_NAME_FULLY_QUALIFIED", end);
            return false;
        }
        if is_ident_start(c) {
            self.identifier();
            return false;
        }
        if c == b'&' {
            let mut next = self.pos + 1;
            while next < self.src.len() && self.src[next].is_ascii_whitespace() {
                next += 1;
            }
            if self.peek(1) != b'&' && self.peek(1) != b'=' {
                let followed = self.src.get(next) == Some(&b'$') || self.src[next.min(self.src.len())..].starts_with(b"...");
                let end = self.pos + 1;
                self.emit(if followed { "T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG" } else { "T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG" }, end);
                return false;
            }
        }
        for (op, name) in OPERATORS {
            if self.starts(op) {
                let end = self.pos + op.len();
                self.emit(name, end);
                return false;
            }
        }
        self.char();
        false
    }

    fn ident_end(&self, mut end: usize) -> usize {
        while end < self.src.len() && is_ident(self.src[end]) {
            end += 1;
        }
        end
    }

    fn name_end(&self, start: usize) -> usize {
        let mut end = self.ident_end(start);
        while self.src.get(end) == Some(&b'\\') && self.src.get(end + 1).is_some_and(|c| is_ident_start(*c)) {
            end = self.ident_end(end + 1);
        }
        end
    }

    fn identifier(&mut self) {
        let end = self.name_end(self.pos);
        let text = String::from_utf8_lossy(&self.src[self.pos..end]).to_ascii_lowercase();
        if text.contains('\\') {
            let name = if text.starts_with("namespace\\") { "T_NAME_RELATIVE" } else { "T_NAME_QUALIFIED" };
            self.emit(name, end);
            return;
        }
        let after_arrow = matches!(self.last_significant(), Some(i) if Some(i) == constant("T_OBJECT_OPERATOR") || Some(i) == constant("T_NULLSAFE_OBJECT_OPERATOR"));
        let after_colon = self.last_significant() == constant("T_PAAMAYIM_NEKUDOTAYIM");
        if after_arrow || (after_colon && text != "class") {
            self.emit("T_STRING", end);
            return;
        }
        if text == "yield" {
            let mut next = end;
            while next < self.src.len() && self.src[next].is_ascii_whitespace() {
                next += 1;
            }
            if self.src.len() >= next + 4 && self.src[next..next + 4].eq_ignore_ascii_case(b"from") && !self.src.get(next + 4).is_some_and(|c| is_ident(*c)) {
                self.emit("T_YIELD_FROM", next + 4);
                return;
            }
        }
        if text == "enum" {
            let mut next = end;
            while next < self.src.len() && self.src[next].is_ascii_whitespace() {
                next += 1;
            }
            let is_decl = next > end && self.src.get(next).is_some_and(|c| is_ident_start(*c))
                && !self.src[next..].iter().take(7).map(|c| c.to_ascii_lowercase()).eq(b"extends".iter().copied())
                && !self.src[next..].iter().take(10).map(|c| c.to_ascii_lowercase()).eq(b"implements".iter().copied());
            self.emit(if is_decl { "T_ENUM" } else { "T_STRING" }, end);
            return;
        }
        let name = KEYWORDS.iter().find(|(k, _)| *k == text).map(|(_, n)| *n).unwrap_or("T_STRING");
        self.emit(name, end);
    }

    fn cast(&self) -> Option<(usize, &'static str)> {
        let mut i = self.pos + 1;
        while i < self.src.len() && matches!(self.src[i], b' ' | b'\t') {
            i += 1;
        }
        let start = i;
        while i < self.src.len() && self.src[i].is_ascii_alphabetic() {
            i += 1;
        }
        let word = String::from_utf8_lossy(&self.src[start..i]).to_ascii_lowercase();
        while i < self.src.len() && matches!(self.src[i], b' ' | b'\t') {
            i += 1;
        }
        if self.src.get(i) != Some(&b')') {
            return None;
        }
        CASTS.iter().find(|(w, _)| *w == word).map(|(_, n)| (i + 1, *n))
    }

    fn number(&mut self) {
        let mut end = self.pos;
        let lower = |i: usize| self.src.get(i).map(|c| c.to_ascii_lowercase()).unwrap_or(0);
        if self.peek(0) == b'0' && matches!(lower(self.pos + 1), b'x' | b'b' | b'o') {
            end += 2;
            while end < self.src.len() && (self.src[end].is_ascii_hexdigit() || self.src[end] == b'_') {
                end += 1;
            }
            self.emit("T_LNUMBER", end);
            return;
        }
        let mut float = false;
        while end < self.src.len() && (self.src[end].is_ascii_digit() || self.src[end] == b'_') {
            end += 1;
        }
        if self.src.get(end) == Some(&b'.') && self.src.get(end + 1).is_none_or(|c| c.is_ascii_digit() || !is_ident_start(*c) && *c != b'.') {
            float = true;
            end += 1;
            while end < self.src.len() && (self.src[end].is_ascii_digit() || self.src[end] == b'_') {
                end += 1;
            }
        }
        if matches!(lower(end), b'e') {
            let mut probe = end + 1;
            if matches!(self.src.get(probe), Some(b'+' | b'-')) {
                probe += 1;
            }
            if self.src.get(probe).is_some_and(u8::is_ascii_digit) {
                float = true;
                end = probe;
                while end < self.src.len() && self.src[end].is_ascii_digit() {
                    end += 1;
                }
            }
        }
        if !float {
            let digits: String = String::from_utf8_lossy(&self.src[self.pos..end]).replace('_', "");
            float = digits.parse::<i64>().is_err();
        }
        self.emit(if float { "T_DNUMBER" } else { "T_LNUMBER" }, end);
    }

    fn single_quoted_end(&self, mut i: usize) -> usize {
        while i < self.src.len() {
            match self.src[i] {
                b'\\' => i += 2,
                b'\'' => return i + 1,
                _ => i += 1,
            }
        }
        self.src.len()
    }

    fn double_quoted(&mut self, prefixed: bool) {
        let start = self.pos + if prefixed { 2 } else { 1 };
        let mut i = start;
        let mut interpolated = false;
        while i < self.src.len() {
            match self.src[i] {
                b'\\' => i += 2,
                b'"' => break,
                b'$' if self.src.get(i + 1).is_some_and(|c| is_ident_start(*c) || *c == b'{') => {
                    interpolated = true;
                    i += 1;
                }
                b'{' if self.src.get(i + 1) == Some(&b'$') => {
                    interpolated = true;
                    i += 1;
                }
                _ => i += 1,
            }
        }
        let end = (i + 1).min(self.src.len());
        if !interpolated {
            self.emit("T_CONSTANT_ENCAPSED_STRING", end);
            return;
        }
        if prefixed {
            self.emit("T_STRING", self.pos + 1);
        }
        self.char();
        self.interpolation(Some(b"\""));
        if self.peek(0) == b'"' {
            self.char();
        }
    }

    fn interpolation(&mut self, terminator: Option<&[u8]>) {
        let mut literal = self.pos;
        let flush = |lexer: &mut Self, literal: usize| {
            if lexer.pos > literal {
                let end = lexer.pos;
                lexer.pos = literal;
                lexer.emit("T_ENCAPSED_AND_WHITESPACE", end);
            }
        };
        while self.pos < self.src.len() {
            if terminator.is_some_and(|t| self.src[self.pos..].starts_with(t)) {
                break;
            }
            let c = self.peek(0);
            if c == b'\\' {
                self.pos += 2;
                continue;
            }
            if c == b'$' && is_ident_start(self.peek(1)) {
                flush(self, literal);
                let end = self.ident_end(self.pos + 1);
                self.emit("T_VARIABLE", end);
                if self.peek(0) == b'[' {
                    self.char();
                    let c = self.peek(0);
                    if c == b'$' {
                        let end = self.ident_end(self.pos + 1);
                        self.emit("T_VARIABLE", end);
                    } else if c.is_ascii_digit() || c == b'-' {
                        let mut end = self.pos + 1;
                        while end < self.src.len() && self.src[end].is_ascii_alphanumeric() {
                            end += 1;
                        }
                        self.emit("T_NUM_STRING", end);
                    } else {
                        let end = self.ident_end(self.pos);
                        self.emit("T_STRING", end);
                    }
                    if self.peek(0) == b']' {
                        self.char();
                    }
                } else if self.starts("->") && is_ident_start(self.peek(2)) {
                    let end = self.pos + 2;
                    self.emit("T_OBJECT_OPERATOR", end);
                    let end = self.ident_end(self.pos);
                    self.emit("T_STRING", end);
                } else if self.starts("?->") && is_ident_start(self.peek(3)) {
                    let end = self.pos + 3;
                    self.emit("T_NULLSAFE_OBJECT_OPERATOR", end);
                    let end = self.ident_end(self.pos);
                    self.emit("T_STRING", end);
                }
                literal = self.pos;
                continue;
            }
            if c == b'{' && self.peek(1) == b'$' {
                flush(self, literal);
                let end = self.pos + 1;
                self.emit("T_CURLY_OPEN", end);
                self.nested_code();
                literal = self.pos;
                continue;
            }
            if c == b'$' && self.peek(1) == b'{' {
                flush(self, literal);
                let end = self.pos + 2;
                self.emit("T_DOLLAR_OPEN_CURLY_BRACES", end);
                let name_end = self.ident_end(self.pos);
                if name_end > self.pos && matches!(self.src.get(name_end), Some(b'}' | b'[')) {
                    self.emit("T_STRING_VARNAME", name_end);
                }
                self.nested_code();
                literal = self.pos;
                continue;
            }
            self.pos += 1;
        }
        flush(self, literal);
    }

    fn nested_code(&mut self) {
        let mut depth = 1;
        while self.pos < self.src.len() {
            match self.peek(0) {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        self.char();
                        return;
                    }
                }
                _ => {}
            }
            if matches!(self.peek(0), b'{' | b'}') {
                self.char();
            } else {
                self.php_token();
            }
        }
    }

    fn heredoc(&mut self) -> bool {
        let mut i = self.pos + 3;
        while matches!(self.src.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        let quote = self.src.get(i).copied().filter(|c| *c == b'\'' || *c == b'"');
        if quote.is_some() {
            i += 1;
        }
        let label_start = i;
        let label_end = self.ident_end(i);
        if label_end == label_start {
            return false;
        }
        let label = self.src[label_start..label_end].to_vec();
        let mut after = label_end;
        if let Some(q) = quote {
            if self.src.get(after) != Some(&q) {
                return false;
            }
            after += 1;
        }
        if self.src.get(after) == Some(&b'\r') {
            after += 1;
        }
        if self.src.get(after) != Some(&b'\n') {
            return false;
        }
        after += 1;
        self.emit("T_START_HEREDOC", after);
        let mut line_start = self.pos;
        let close = loop {
            if line_start >= self.src.len() {
                break None;
            }
            let mut j = line_start;
            while matches!(self.src.get(j), Some(b' ' | b'\t')) {
                j += 1;
            }
            if self.src[j..].starts_with(&label) && !self.src.get(j + label.len()).is_some_and(|c| is_ident(*c)) {
                break Some((line_start, j));
            }
            match find(self.src, line_start, b"\n") {
                Some(n) => line_start = n + 1,
                None => break None,
            }
        };
        let Some((close_line, label_at)) = close else {
            let end = self.src.len();
            self.emit("T_ENCAPSED_AND_WHITESPACE", end);
            return true;
        };
        if quote == Some(b'\'') {
            if close_line > self.pos {
                self.emit("T_ENCAPSED_AND_WHITESPACE", close_line);
            }
        } else {
            let saved = self.src;
            let limited = &saved[..close_line];
            self.src = limited;
            self.interpolation(None);
            self.src = saved;
        }
        let end = label_at + label.len();
        self.pos = self.pos.max(close_line);
        self.emit("T_END_HEREDOC", end);
        true
    }
}

fn find(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    haystack.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

pub fn tokenize(source: &[u8]) -> Vec<(Option<i64>, Vec<u8>, usize)> {
    let mut lexer = Lexer { src: source, pos: 0, line: 1, out: Vec::new() };
    lexer.run();
    lexer
        .out
        .into_iter()
        .map(|t| match t {
            Token::Char(c) => (None, vec![c], 0),
            Token::Full(id, text, line) => (Some(id), text, line),
        })
        .collect()
}

pub fn token_get_all(args: &[Value]) -> Result<Value> {
    let text = arg(args, 0).to_php_string();
    let source = crate::bytes::to_bytes(&text);
    let mut out = Array::new();
    for (id, text, line) in tokenize(&source) {
        let text = Value::from(crate::bytes::from_bytes(&text));
        match id {
            None => out.push(text),
            Some(id) => out.push(Value::from(vec![Value::Int(id), text, Value::Int(line as i64)])),
        }
    }
    Ok(Value::from(out))
}
