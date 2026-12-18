use std::cell::RefCell;
use std::sync::LazyLock;

use regex_automata::hybrid::dfa::{Cache, DFA};
use regex_automata::nfa::thompson;
use regex_automata::util::syntax;
use regex_automata::{Anchored, Input, MatchKind};

use super::calendar::{UNSET, daynr_from_weeknr, valid_date, valid_time};
use super::time::{
    FIRST_DAY_OF_MONTH, LAST_DAY_OF_MONTH, SPECIAL_DAY_OF_WEEK_IN_MONTH, SPECIAL_LAST_DAY_OF_WEEK_IN_MONTH, Time,
    ZONE_ABBR, ZONE_ID, ZONE_OFFSET,
};
use super::zone;

#[derive(Clone, Debug, Default)]
pub struct Errors {
    pub errors: Vec<(usize, u8, String)>,
    pub warnings: Vec<(usize, u8, String)>,
}

impl Errors {
    pub fn first_error(&self) -> Option<&(usize, u8, String)> {
        self.errors.first()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    Yesterday,
    Now,
    Noon,
    Midnight,
    Tomorrow,
    Timestamp,
    TimestampMs,
    FirstLastDayOf,
    BackFrontOf,
    WeekdayOf,
    Time12,
    Mssqltime,
    Time24,
    Gnunocolon,
    Iso8601nocolon,
    American,
    IsoDate4,
    IsoDate2,
    IsoDateX,
    Gnudateshorter,
    Gnudateshort,
    Datefull,
    Pointeddate4,
    Pointeddate2,
    Datenoday,
    Datenodayrev,
    Datetextual,
    Datenoyearrev,
    Datenocolon,
    Xmlrpc,
    Pgydotd,
    Isoweekday,
    Isoweek,
    Pgtextshort,
    Pgtextreverse,
    Clf,
    Year4,
    Ago,
    Daytext,
    Relativetextweek,
    Relativetext,
    Monthtext,
    Tz,
    DateShortTime12,
    DateShortTime,
    Relative,
    Separator,
    Space,
    Nul,
    Any,
}

fn j(parts: &[&str]) -> String {
    parts.concat()
}

fn grammar() -> Vec<(Rule, String)> {
    let space = r"(?:[ \t]+|(?:\xC2\xA0)+|(?:\xE2\x80\xAF)+)";
    let frac = r"(?:\.[0-9]+)";
    let hour24 = "(?:[01]?[0-9]|2[0-4])";
    let hour24lz = "(?:[01][0-9]|2[0-4])";
    let hour12 = "(?:0?[1-9]|1[0-2])";
    let minute = "(?:[0-5]?[0-9])";
    let minutelz = "(?:[0-5][0-9])";
    let second = "(?:[0-5]?[0-9]|60)";
    let secondlz = "(?:[0-5][0-9]|60)";
    let meridian = r"(?:[AaPp]\.?[Mm]\.?[\x00\t ])";
    let tz = r"(?:\(?[A-Za-z]{1,6}\)?|[A-Z][a-z]+(?:[_/\-][A-Za-z]+)+)";
    let tzcorrection = j(&[
        r"(?:(?:GMT)?[+\-](?:",
        hour24,
        "(?::?",
        minute,
        ")?|",
        hour24lz,
        minutelz,
        secondlz,
        "|",
        hour24lz,
        ":",
        minutelz,
        ":",
        secondlz,
        "))",
    ]);
    let daysuf = "(?:st|nd|rd|th)";
    let month = "(?:0?[0-9]|1[0-2])";
    let day = j(&["(?:(?:[0-2]?[0-9]|3[01])", daysuf, "?)"]);
    let year = "(?:[0-9]{1,4})";
    let year2 = "(?:[0-9]{2})";
    let year4 = "(?:[0-9]{4})";
    let year4withsign = r"(?:[+\-]?[0-9]{4})";
    let yearx = r"(?:[+\-][0-9]{5,19})";
    let dayofyear = "(?:00[1-9]|0[1-9][0-9]|[12][0-9][0-9]|3[0-5][0-9]|36[0-6])";
    let weekofyear = "(?:0[1-9]|[1-4][0-9]|5[0-3])";
    let monthlz = "(?:0[0-9]|1[0-2])";
    let daylz = "(?:0[0-9]|[12][0-9]|3[01])";
    let dayfulls = "(?i:sundays|mondays|tuesdays|wednesdays|thursdays|fridays|saturdays)";
    let dayfull = "(?i:sunday|monday|tuesday|wednesday|thursday|friday|saturday)";
    let dayabbr = "(?i:sun|mon|tue|wed|thu|fri|sat)";
    let dayspecial = "(?i:weekday|weekdays)";
    let daytext = j(&["(?:", dayfulls, "|", dayfull, "|", dayabbr, "|", dayspecial, ")"]);
    let monthfull = "(?i:january|february|march|april|may|june|july|august|september|october|november|december)";
    let monthabbr = "(?i:jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)";
    let monthroman = "(?:I|II|III|IV|V|VI|VII|VIII|IX|X|XI|XII)";
    let monthtext = j(&["(?:", monthfull, "|", monthabbr, "|", monthroman, ")"]);
    let t = "(?i:t)";
    let timetiny12 = j(&[hour12, space, "?", meridian]);
    let timeshort12 = j(&[hour12, "[:.]", minutelz, space, "?", meridian]);
    let timelong12 = j(&[hour12, "[:.]", minute, "[:.]", secondlz, space, "?", meridian]);
    let timetiny24 = j(&[t, hour24]);
    let timeshort24 = j(&[t, "?", hour24, "[:.]", minute]);
    let timelong24 = j(&[t, "?", hour24, "[:.]", minute, "[:.]", second]);
    let iso8601long = j(&[t, "?", hour24, "[:.]", minute, "[:.]", second, frac]);
    let iso8601normtz =
        j(&[t, "?", hour24, "[:.]", minute, "[:.]", secondlz, space, "?(?:", &tzcorrection, "|", tz, ")"]);
    let gnunocolon = j(&[t, "?", hour24lz, minutelz]);
    let iso8601nocolon = j(&[t, "?", hour24lz, minutelz, secondlz]);
    let americanshort = j(&[month, "/", &day]);
    let american = j(&[month, "/", &day, "/", year]);
    let iso8601dateslash = j(&[year4, "/", monthlz, "/", daylz, "/?"]);
    let dateslash = j(&[year4, "/", month, "/", &day]);
    let iso8601date4 = j(&[year4withsign, "-", monthlz, "-", daylz]);
    let iso8601date2 = j(&[year2, "-", monthlz, "-", daylz]);
    let iso8601datex = j(&[yearx, "-", monthlz, "-", daylz]);
    let gnudateshorter = j(&[year4, "-", month]);
    let gnudateshort = j(&[year, "-", month, "-", &day]);
    let pointeddate4 = j(&[&day, r"[.\t\-]", month, r"[.\-]", year4]);
    let pointeddate2 = j(&[&day, r"[.\t]", month, r"\.", year2]);
    let datefull = j(&[&day, r"[ \t.\-]*", &monthtext, r"[ \t.\-]*", year]);
    let datenoday = j(&[&monthtext, r"[ .\t\-]*", year4]);
    let datenodayrev = j(&[year4, r"[ .\t\-]*", &monthtext]);
    let datetextual = j(&[&monthtext, r"[ .\t\-]*", &day, r"[,.stndrh\t ]+", year]);
    let datenoyear = j(&[&monthtext, r"[ .\t\-]*", &day, r"(?:[,.stndrh\t ]+|\x00)"]);
    let datenoyearrev = j(&[&day, r"[ .\t\-]*", &monthtext]);
    let datenocolon = j(&[year4, monthlz, daylz]);
    let soap = j(&[year4, "-", monthlz, "-", daylz, "T", hour24lz, ":", minutelz, ":", secondlz, frac, "(?:", &tzcorrection, ")?"]);
    let xmlrpc = j(&[year4, monthlz, daylz, "T", hour24, ":", minutelz, ":", secondlz]);
    let xmlrpcnocolon = j(&[year4, monthlz, daylz, t, hour24, minutelz, secondlz]);
    let wddx = j(&[year4, "-", month, "-", &day, "T", hour24, ":", minute, ":", second]);
    let pgydotd = j(&[year4, r"[.\-]?", dayofyear]);
    let pgtextshort = j(&[monthabbr, "-", daylz, "-", year]);
    let pgtextreverse = j(&[year, "-", monthabbr, "-", daylz]);
    let mssqltime = j(&[hour12, ":", minutelz, ":", secondlz, "[:.][0-9]+", meridian]);
    let isoweekday = j(&[year4, "-?W", weekofyear, "-?[0-7]"]);
    let isoweek = j(&[year4, "-?W", weekofyear]);
    let exif = j(&[year4, ":", monthlz, ":", daylz, " ", hour24lz, ":", minutelz, ":", secondlz]);
    let firstdayof = "(?i:first day of)";
    let lastdayof = "(?i:last day of)";
    let backof = j(&["(?i:back of )", hour24, "(?:", space, "?", meridian, ")?"]);
    let frontof = j(&["(?i:front of )", hour24, "(?:", space, "?", meridian, ")?"]);
    let clf = j(&[&day, "/", monthabbr, "/", year4, ":", hour24lz, ":", minutelz, ":", secondlz, space, &tzcorrection]);
    let timestamp = r"@\-?[0-9]+";
    let timestampms = r"@\-?[0-9]+\.[0-9]{0,6}";
    let reltextnumber = "(?i:first|second|third|fourth|fifth|sixth|seventh|eight|eighth|ninth|tenth|eleventh|twelfth)";
    let reltexttext = "(?i:next|last|previous|this)";
    let reltextunit = j(&[
        r"(?:(?i:ms)|\xC2\xB5(?i:s)|(?:(?i:msec|millisecond|\xC2\xB5sec|microsecond|usec|sec|second|min|minute|hour|day|fortnight|forthnight|month|year)(?i:s)?)|(?i:weeks)|",
        &daytext,
        ")",
    ]);
    let relnumber = r"(?:[+\-]*[ \t]*[0-9]{1,13})";
    let relative = j(&[relnumber, space, "?(?:", &reltextunit, "|(?i:week))"]);
    let relativetext = j(&["(?:", reltextnumber, "|", reltexttext, ")", space, &reltextunit]);
    let relativetextweek = j(&[reltexttext, space, "(?i:week)"]);
    let weekdayof = j(&["(?:", reltextnumber, "|", reltexttext, ")", space, "(?:", dayfulls, "|", dayfull, "|", dayabbr, ")", space, "(?i:of)"]);
    let alt = |parts: &[&str]| j(&["(?:", &parts.join("|"), ")"]);
    vec![
        (Rule::Yesterday, "(?i:yesterday)".into()),
        (Rule::Now, "(?i:now)".into()),
        (Rule::Noon, "(?i:noon)".into()),
        (Rule::Midnight, "(?i:midnight|today)".into()),
        (Rule::Tomorrow, "(?i:tomorrow)".into()),
        (Rule::Timestamp, timestamp.into()),
        (Rule::TimestampMs, timestampms.into()),
        (Rule::FirstLastDayOf, alt(&[firstdayof, lastdayof])),
        (Rule::BackFrontOf, alt(&[&backof, &frontof])),
        (Rule::WeekdayOf, weekdayof),
        (Rule::Time12, alt(&[&timetiny12, &timeshort12, &timelong12])),
        (Rule::Mssqltime, mssqltime),
        (Rule::Time24, alt(&[&timetiny24, &timeshort24, &timelong24, &iso8601long])),
        (Rule::Gnunocolon, gnunocolon),
        (Rule::Iso8601nocolon, iso8601nocolon),
        (Rule::American, alt(&[&americanshort, &american])),
        (Rule::IsoDate4, alt(&[&iso8601date4, &iso8601dateslash, &dateslash])),
        (Rule::IsoDate2, iso8601date2),
        (Rule::IsoDateX, iso8601datex),
        (Rule::Gnudateshorter, gnudateshorter),
        (Rule::Gnudateshort, gnudateshort),
        (Rule::Datefull, datefull),
        (Rule::Pointeddate4, pointeddate4),
        (Rule::Pointeddate2, pointeddate2),
        (Rule::Datenoday, datenoday),
        (Rule::Datenodayrev, datenodayrev),
        (Rule::Datetextual, alt(&[&datetextual, &datenoyear])),
        (Rule::Datenoyearrev, datenoyearrev),
        (Rule::Datenocolon, datenocolon),
        (Rule::Xmlrpc, alt(&[&xmlrpc, &xmlrpcnocolon, &soap, &wddx, &exif])),
        (Rule::Pgydotd, pgydotd),
        (Rule::Isoweekday, isoweekday),
        (Rule::Isoweek, isoweek),
        (Rule::Pgtextshort, pgtextshort),
        (Rule::Pgtextreverse, pgtextreverse),
        (Rule::Clf, clf),
        (Rule::Year4, year4.into()),
        (Rule::Ago, "(?i:ago)".into()),
        (Rule::Daytext, daytext.clone()),
        (Rule::Relativetextweek, relativetextweek),
        (Rule::Relativetext, relativetext),
        (Rule::Monthtext, alt(&[monthfull, monthabbr])),
        (Rule::Tz, alt(&[&tzcorrection, tz])),
        (Rule::DateShortTime12, alt(&[&j(&[&datenoyear, &timeshort12]), &j(&[&datenoyear, &timelong12])])),
        (
            Rule::DateShortTime,
            alt(&[&j(&[&datenoyear, &timeshort24]), &j(&[&datenoyear, &timelong24]), &j(&[&datenoyear, &iso8601normtz])]),
        ),
        (Rule::Relative, relative),
        (Rule::Separator, "[.,]".into()),
        (Rule::Space, space.into()),
        (Rule::Nul, r"[\x00\n]".into()),
        (Rule::Any, r"(?s:.)".into()),
    ]
}

struct Matcher {
    rules: Vec<Rule>,
    dfas: Vec<DFA>,
}

static MATCHER: LazyLock<Matcher> = LazyLock::new(|| {
    let mut rules = Vec::new();
    let mut dfas = Vec::new();
    for (rule, pattern) in grammar() {
        let dfa = DFA::builder()
            .configure(DFA::config().match_kind(MatchKind::All))
            .syntax(syntax::Config::new().unicode(false).utf8(false))
            .thompson(thompson::Config::new().utf8(false))
            .build(&pattern)
            .unwrap_or_else(|e| panic!("date grammar {rule:?}: {e}"));
        rules.push(rule);
        dfas.push(dfa);
    }
    Matcher { rules, dfas }
});

thread_local! {
    static CACHES: RefCell<Vec<Cache>> = RefCell::new(MATCHER.dfas.iter().map(DFA::create_cache).collect());
}

fn longest(hay: &[u8], at: usize) -> (Rule, usize) {
    let matcher = &*MATCHER;
    CACHES.with(|caches| {
        let mut caches = caches.borrow_mut();
        let mut best = (Rule::Any, 1usize, usize::MAX);
        for (index, dfa) in matcher.dfas.iter().enumerate() {
            let input = Input::new(hay).span(at..hay.len()).anchored(Anchored::Yes);
            if let Ok(Some(found)) = dfa.try_search_fwd(&mut caches[index], &input) {
                let len = found.offset() - at;
                if len > 0 && (len > best.1 || (len == best.1 && index < best.2)) {
                    best = (matcher.rules[index], len, index);
                }
            }
        }
        (best.0, best.1)
    })
}

pub struct Ptr<'a> {
    s: &'a [u8],
    pub i: usize,
}

impl<'a> Ptr<'a> {
    pub fn new(s: &'a [u8]) -> Ptr<'a> {
        Ptr { s, i: 0 }
    }

    pub fn at(&self, offset: usize) -> u8 {
        self.s.get(self.i + offset).copied().unwrap_or(0)
    }

    pub fn cur(&self) -> u8 {
        self.at(0)
    }

    pub fn bump(&mut self) {
        self.i += 1;
    }

    pub fn get_nr_ex(&mut self, max: usize) -> (i64, usize) {
        while !self.cur().is_ascii_digit() {
            if self.cur() == 0 {
                return (UNSET, 0);
            }
            self.bump();
        }
        let begin = self.i;
        while self.cur().is_ascii_digit() && self.i - begin < max {
            self.bump();
        }
        let text = std::str::from_utf8(&self.s[begin..self.i]).unwrap_or("0");
        (text.parse::<i64>().unwrap_or(i64::MAX), self.i - begin)
    }

    pub fn get_nr(&mut self, max: usize) -> i64 {
        self.get_nr_ex(max).0
    }

    pub fn skip_day_suffix(&mut self) {
        if matches!(self.cur(), b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            return;
        }
        let pair = [self.cur().to_ascii_lowercase(), self.at(1).to_ascii_lowercase()];
        if matches!(&pair, b"nd" | b"rd" | b"st" | b"th") {
            self.i += 2;
        }
    }

    pub fn get_frac_nr(&mut self) -> i64 {
        while self.cur() != b'.' && self.cur() != b':' && !self.cur().is_ascii_digit() {
            if self.cur() == 0 {
                return UNSET;
            }
            self.bump();
        }
        let begin = self.i;
        while self.cur() == b'.' || self.cur() == b':' || self.cur().is_ascii_digit() {
            self.bump();
        }
        let len = (self.i - begin) as i32;
        let body = &self.s[begin + 1..self.i];
        let digits: String = body.iter().take_while(|b| b.is_ascii_digit() || **b == b'.').map(|b| *b as char).collect();
        let digits = match digits.find('.').map(|p| digits[p + 1..].find('.').map(|q| p + 1 + q)) {
            Some(Some(second)) => digits[..second].to_owned(),
            _ => digits,
        };
        let value: f64 = digits.parse().unwrap_or(0.0);
        (value * 10f64.powi(7 - len)) as i64
    }

    pub fn get_signed_nr(&mut self, max: usize, errors: &mut Vec<String>) -> i64 {
        while !self.cur().is_ascii_digit() && self.cur() != b'+' && self.cur() != b'-' {
            if self.cur() == 0 {
                errors.push("Found unexpected data".into());
                return 0;
            }
            self.bump();
        }
        let mut negative = false;
        while self.cur() == b'+' || self.cur() == b'-' {
            if self.cur() == b'-' {
                negative = !negative;
            }
            self.bump();
        }
        while !self.cur().is_ascii_digit() {
            if self.cur() == 0 {
                errors.push("Found unexpected data".into());
                return 0;
            }
            self.bump();
        }
        let begin = self.i;
        while self.cur().is_ascii_digit() && self.i - begin < max {
            self.bump();
        }
        let text = std::str::from_utf8(&self.s[begin..self.i]).unwrap_or("0");
        match text.parse::<i64>() {
            Ok(v) => {
                if negative {
                    -v
                } else {
                    v
                }
            }
            Err(_) => {
                if negative && text.trim_start_matches('0') == "9223372036854775808" {
                    return i64::MIN;
                }
                errors.push("Number out of range".into());
                0
            }
        }
    }

    fn word_alpha(&mut self) -> String {
        let begin = self.i;
        while self.cur().is_ascii_alphabetic() {
            self.bump();
        }
        String::from_utf8_lossy(&self.s[begin..self.i]).to_ascii_lowercase()
    }

    pub fn lookup_relative_text(&mut self) -> (i64, i64) {
        let word = self.word_alpha();
        let mut found = (0, 0);
        for (name, behavior, value) in RELTEXT {
            if word == *name {
                found = (*value, *behavior);
            }
        }
        found
    }

    pub fn get_relative_text(&mut self) -> (i64, i64) {
        while matches!(self.cur(), b' ' | b'\t' | b'-' | b'/') {
            self.bump();
        }
        self.lookup_relative_text()
    }

    pub fn lookup_month(&mut self) -> i64 {
        let word = self.word_alpha();
        let mut value = 0;
        for (name, m) in MONTHS {
            if word == *name {
                value = *m;
            }
        }
        value
    }

    pub fn get_month(&mut self) -> i64 {
        while matches!(self.cur(), b' ' | b'\t' | b'-' | b'.' | b'/') {
            self.bump();
        }
        self.lookup_month()
    }

    pub fn eat_spaces(&mut self) {
        loop {
            if self.cur() == b' ' || self.cur() == b'\t' {
                self.bump();
            } else if self.cur() == 0xe2 && self.at(1) == 0x80 && self.at(2) == 0xaf {
                self.i += 3;
            } else if self.cur() == 0xc2 && self.at(1) == 0xa0 {
                self.i += 2;
            } else {
                break;
            }
        }
    }

    pub fn eat_until_separator(&mut self) {
        self.bump();
        while self.cur() != 0 && !b" \t.,:;/-0123456789".contains(&self.cur()) {
            self.bump();
        }
    }

    pub fn lookup_relunit(&mut self) -> Option<(Unit, i64)> {
        let begin = self.i;
        while !matches!(self.cur(), 0 | b' ' | b',' | b'\t' | b';' | b':' | b'/' | b'.' | b'-' | b'(' | b')') {
            self.bump();
        }
        let word = String::from_utf8_lossy(&self.s[begin..self.i]).to_ascii_lowercase();
        RELUNITS.iter().find(|(name, _, _)| *name == word).map(|(_, unit, mult)| (*unit, *mult))
    }

    pub fn meridian(&mut self, h: i64) -> i64 {
        while !matches!(self.cur(), b'A' | b'a' | b'P' | b'p') {
            if self.cur() == 0 {
                break;
            }
            self.bump();
        }
        let mut retval = 0;
        if matches!(self.cur(), b'a' | b'A') {
            if h == 12 {
                retval = -12;
            }
        } else if h != 12 {
            retval = 12;
        }
        self.bump();
        if self.cur() == b'.' {
            self.bump();
        }
        if matches!(self.cur(), b'M' | b'm') {
            self.bump();
        }
        if self.cur() == b'.' {
            self.bump();
        }
        retval
    }

    pub fn meridian_with_check(&mut self, h: i64) -> Option<i64> {
        while self.cur() != 0 && !matches!(self.cur(), b'A' | b'a' | b'P' | b'p') {
            self.bump();
        }
        if self.cur() == 0 {
            return None;
        }
        let mut retval = 0;
        if matches!(self.cur(), b'a' | b'A') {
            if h == 12 {
                retval = -12;
            }
        } else if h != 12 {
            retval = 12;
        }
        self.bump();
        if self.cur() == b'.' {
            self.bump();
            if !matches!(self.cur(), b'm' | b'M') {
                return None;
            }
            self.bump();
            if self.cur() != b'.' {
                return None;
            }
            self.bump();
        } else if matches!(self.cur(), b'm' | b'M') {
            self.bump();
        } else {
            return None;
        }
        Some(retval)
    }

    fn parse_tz_cor(&mut self) -> Option<i64> {
        let begin = self.i;
        while self.cur().is_ascii_digit() || self.cur() == b':' {
            self.bump();
        }
        let text = &self.s[begin..self.i];
        let num = |from: usize| -> i64 {
            let digits: String = text.get(from..).unwrap_or(&[]).iter().take_while(|b| b.is_ascii_digit()).map(|b| *b as char).collect();
            digits.parse().unwrap_or(0)
        };
        match text.len() {
            1 | 2 => Some(num(0) * 3600),
            3 | 4 => {
                if text[1] == b':' {
                    Some(num(0) * 3600 + num(2) * 60)
                } else if text[2] == b':' {
                    Some(num(0) * 3600 + num(3) * 60)
                } else {
                    let v = num(0);
                    Some((v / 100) * 3600 + (v % 100) * 60)
                }
            }
            5 if text[2] == b':' => Some(num(0) * 3600 + num(3) * 60),
            6 => {
                let v = num(0);
                Some((v / 10_000) * 3600 + ((v / 100) % 100) * 60 + v % 100)
            }
            8 if text[2] == b':' && text[5] == b':' => Some(num(0) * 3600 + num(3) * 60 + num(6)),
            _ => None,
        }
    }

    pub fn parse_zone(&mut self, t: &mut Time) -> (i64, bool) {
        let mut parens = 0;
        while matches!(self.cur(), b' ' | b'\t' | b'(') {
            if self.cur() == b'(' {
                parens += 1;
            }
            self.bump();
        }
        if self.cur() == b'G' && self.at(1) == b'M' && self.at(2) == b'T' && matches!(self.at(3), b'+' | b'-') {
            self.i += 3;
        }
        let found;
        let retval;
        if self.cur() == b'+' || self.cur() == b'-' {
            let negative = self.cur() == b'-';
            self.bump();
            t.is_localtime = true;
            t.zone_type = ZONE_OFFSET;
            t.dst = 0;
            let cor = self.parse_tz_cor();
            found = cor.is_some();
            retval = cor.unwrap_or(0) * if negative { -1 } else { 1 };
        } else {
            t.is_localtime = true;
            let begin = self.i;
            while self.cur().is_ascii_alphanumeric() || matches!(self.cur(), b'/' | b'_' | b'-' | b'+') {
                self.bump();
            }
            let word = String::from_utf8_lossy(&self.s[begin..self.i]).to_string();
            let mut hits = 0;
            let mut offset = 0;
            if word.len() < 6
                && let Some((dst, gmtoffset)) = zone::abbreviation(&word)
            {
                offset = gmtoffset - dst * 3600;
                t.dst = dst;
                t.zone_type = ZONE_ABBR;
                t.abbr = Some(word.to_ascii_uppercase());
                hits = 1;
            }
            if (hits == 0 || word == "UTC")
                && let Some(tz) = zone::find(&word)
            {
                t.tz = Some(tz);
                t.zone_type = ZONE_ID;
                hits += 1;
            }
            found = hits > 0;
            retval = offset;
        }
        while parens > 0 && self.cur() == b')' {
            parens -= 1;
            self.bump();
        }
        (retval, found)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Microsec,
    Second,
    Minute,
    Hour,
    Day,
    Month,
    Year,
    Weekday,
    Special,
}

const RELUNITS: &[(&str, Unit, i64)] = &[
    ("ms", Unit::Microsec, 1000),
    ("msec", Unit::Microsec, 1000),
    ("msecs", Unit::Microsec, 1000),
    ("millisecond", Unit::Microsec, 1000),
    ("milliseconds", Unit::Microsec, 1000),
    ("\u{b5}s", Unit::Microsec, 1),
    ("usec", Unit::Microsec, 1),
    ("usecs", Unit::Microsec, 1),
    ("\u{b5}sec", Unit::Microsec, 1),
    ("\u{b5}secs", Unit::Microsec, 1),
    ("microsecond", Unit::Microsec, 1),
    ("microseconds", Unit::Microsec, 1),
    ("sec", Unit::Second, 1),
    ("secs", Unit::Second, 1),
    ("second", Unit::Second, 1),
    ("seconds", Unit::Second, 1),
    ("min", Unit::Minute, 1),
    ("mins", Unit::Minute, 1),
    ("minute", Unit::Minute, 1),
    ("minutes", Unit::Minute, 1),
    ("hour", Unit::Hour, 1),
    ("hours", Unit::Hour, 1),
    ("day", Unit::Day, 1),
    ("days", Unit::Day, 1),
    ("week", Unit::Day, 7),
    ("weeks", Unit::Day, 7),
    ("fortnight", Unit::Day, 14),
    ("fortnights", Unit::Day, 14),
    ("forthnight", Unit::Day, 14),
    ("forthnights", Unit::Day, 14),
    ("month", Unit::Month, 1),
    ("months", Unit::Month, 1),
    ("year", Unit::Year, 1),
    ("years", Unit::Year, 1),
    ("mondays", Unit::Weekday, 1),
    ("monday", Unit::Weekday, 1),
    ("mon", Unit::Weekday, 1),
    ("tuesdays", Unit::Weekday, 2),
    ("tuesday", Unit::Weekday, 2),
    ("tue", Unit::Weekday, 2),
    ("wednesdays", Unit::Weekday, 3),
    ("wednesday", Unit::Weekday, 3),
    ("wed", Unit::Weekday, 3),
    ("thursdays", Unit::Weekday, 4),
    ("thursday", Unit::Weekday, 4),
    ("thu", Unit::Weekday, 4),
    ("fridays", Unit::Weekday, 5),
    ("friday", Unit::Weekday, 5),
    ("fri", Unit::Weekday, 5),
    ("saturdays", Unit::Weekday, 6),
    ("saturday", Unit::Weekday, 6),
    ("sat", Unit::Weekday, 6),
    ("sundays", Unit::Weekday, 0),
    ("sunday", Unit::Weekday, 0),
    ("sun", Unit::Weekday, 0),
    ("weekday", Unit::Special, 1),
    ("weekdays", Unit::Special, 1),
];

const RELTEXT: &[(&str, i64, i64)] = &[
    ("first", 0, 1),
    ("next", 0, 1),
    ("second", 0, 2),
    ("third", 0, 3),
    ("fourth", 0, 4),
    ("fifth", 0, 5),
    ("sixth", 0, 6),
    ("seventh", 0, 7),
    ("eight", 0, 8),
    ("eighth", 0, 8),
    ("ninth", 0, 9),
    ("tenth", 0, 10),
    ("eleventh", 0, 11),
    ("twelfth", 0, 12),
    ("last", 0, -1),
    ("previous", 0, -1),
    ("this", 1, 0),
];

pub const MONTHS: &[(&str, i64)] = &[
    ("jan", 1),
    ("feb", 2),
    ("mar", 3),
    ("apr", 4),
    ("may", 5),
    ("jun", 6),
    ("jul", 7),
    ("aug", 8),
    ("sep", 9),
    ("sept", 9),
    ("oct", 10),
    ("nov", 11),
    ("dec", 12),
    ("i", 1),
    ("ii", 2),
    ("iii", 3),
    ("iv", 4),
    ("v", 5),
    ("vi", 6),
    ("vii", 7),
    ("viii", 8),
    ("ix", 9),
    ("x", 10),
    ("xi", 11),
    ("xii", 12),
    ("january", 1),
    ("february", 2),
    ("march", 3),
    ("april", 4),
    ("may", 5),
    ("june", 6),
    ("july", 7),
    ("august", 8),
    ("september", 9),
    ("october", 10),
    ("november", 11),
    ("december", 12),
];

fn process_year(y: i64, len: usize) -> i64 {
    if y == UNSET || len >= 4 {
        y
    } else if y < 100 {
        if y < 70 { y + 2000 } else { y + 1900 }
    } else {
        y
    }
}

struct Scanner {
    time: Time,
    errors: Errors,
    tok: usize,
    tok_char: u8,
}

enum Abort {
    Stop,
}

impl Scanner {
    fn error(&mut self, message: &str) {
        self.errors.errors.push((self.tok, self.tok_char, message.to_owned()));
    }

    fn warning(&mut self, message: &str) {
        self.errors.warnings.push((self.tok, self.tok_char, message.to_owned()));
    }

    fn have_time(&mut self) -> Result<(), Abort> {
        if self.time.have_time != 0 {
            self.error("Double time specification");
            return Err(Abort::Stop);
        }
        self.time.have_time = 1;
        self.time.h = 0;
        self.time.i = 0;
        self.time.s = 0;
        self.time.us = 0;
        Ok(())
    }

    fn unhave_time(&mut self) {
        self.time.have_time = 0;
        self.time.h = 0;
        self.time.i = 0;
        self.time.s = 0;
        self.time.us = 0;
    }

    fn have_date(&mut self) -> Result<(), Abort> {
        if self.time.have_date != 0 {
            self.error("Double date specification");
            return Err(Abort::Stop);
        }
        self.time.have_date = 1;
        Ok(())
    }

    fn unhave_date(&mut self) {
        self.time.have_date = 0;
        self.time.d = 0;
        self.time.m = 0;
        self.time.y = 0;
    }

    fn have_tz(&mut self) -> Result<(), Abort> {
        if self.time.have_zone != 0 {
            if self.time.have_zone > 1 {
                self.error("Double timezone specification");
            } else {
                self.warning("Double timezone specification");
            }
            self.time.have_zone += 1;
            return Err(Abort::Stop);
        }
        self.time.have_zone += 1;
        Ok(())
    }

    fn signed(&mut self, p: &mut Ptr, max: usize) -> i64 {
        let mut errors = Vec::new();
        let value = p.get_signed_nr(max, &mut errors);
        for e in errors {
            self.error(&e);
        }
        value
    }

    fn zone(&mut self, p: &mut Ptr) {
        let (z, found) = p.parse_zone(&mut self.time);
        self.time.z = z;
        if !found {
            self.error("The timezone could not be found in the database");
        }
    }

    fn set_relative(&mut self, p: &mut Ptr, amount: i64, behavior: i64, keep_time: bool) {
        let Some((unit, mult)) = p.lookup_relunit() else { return };
        let r = &mut self.time.relative;
        let add = |field: &mut i64| *field = field.wrapping_add(amount.wrapping_mul(mult));
        match unit {
            Unit::Microsec => add(&mut r.us),
            Unit::Second => add(&mut r.s),
            Unit::Minute => add(&mut r.i),
            Unit::Hour => add(&mut r.h),
            Unit::Day => add(&mut r.d),
            Unit::Month => add(&mut r.m),
            Unit::Year => add(&mut r.y),
            Unit::Weekday => {
                self.time.have_relative = true;
                self.time.relative.have_weekday_relative = true;
                if !keep_time {
                    self.unhave_time();
                }
                let r = &mut self.time.relative;
                r.d += (if amount > 0 { amount - 1 } else { amount }) * 7;
                r.weekday = mult;
                r.weekday_behavior = behavior;
            }
            Unit::Special => {
                self.time.have_relative = true;
                self.time.relative.have_special_relative = true;
                if !keep_time {
                    self.unhave_time();
                }
                self.time.relative.special_type = mult;
                self.time.relative.special_amount = amount;
            }
        }
    }

    fn act(&mut self, rule: Rule, token: &[u8]) -> Result<(), Abort> {
        let mut buf = token.to_vec();
        buf.push(0);
        let mut p = Ptr::new(&buf);
        match rule {
            Rule::Yesterday => {
                self.time.have_relative = true;
                self.unhave_time();
                self.time.relative.d = -1;
            }
            Rule::Now | Rule::Separator | Rule::Space | Rule::Nul => {}
            Rule::Noon => {
                self.unhave_time();
                self.have_time()?;
                self.time.h = 12;
            }
            Rule::Midnight => self.unhave_time(),
            Rule::Tomorrow => {
                self.time.have_relative = true;
                self.unhave_time();
                self.time.relative.d = 1;
            }
            Rule::Timestamp | Rule::TimestampMs => {
                self.time.have_relative = true;
                self.unhave_date();
                self.unhave_time();
                self.have_tz()?;
                let negative = p.at(1) == b'-';
                let i = self.signed(&mut p, 24);
                let mut us = 0;
                if rule == Rule::TimestampMs {
                    let before = p.i;
                    us = self.signed(&mut p, 6);
                    us *= 10i64.pow((7 - (p.i - before) as u32).min(18));
                    if negative {
                        us = -us;
                    }
                }
                let t = &mut self.time;
                t.y = 1970;
                t.m = 1;
                t.d = 1;
                t.h = 0;
                t.i = 0;
                t.s = 0;
                t.us = 0;
                t.relative.s += i;
                if rule == Rule::TimestampMs {
                    t.relative.us = us;
                }
                t.is_localtime = true;
                t.zone_type = ZONE_OFFSET;
                t.z = 0;
                t.dst = 0;
            }
            Rule::FirstLastDayOf => {
                self.time.have_relative = true;
                self.time.relative.first_last_day_of =
                    if matches!(p.cur(), b'l' | b'L') { LAST_DAY_OF_MONTH } else { FIRST_DAY_OF_MONTH };
            }
            Rule::BackFrontOf => {
                self.unhave_time();
                self.have_time()?;
                if p.cur() == b'b' {
                    self.time.h = p.get_nr(2);
                    self.time.i = 15;
                } else {
                    self.time.h = p.get_nr(2) - 1;
                    self.time.i = 45;
                }
                if p.cur() != 0 {
                    p.eat_spaces();
                    self.time.h += p.meridian(self.time.h);
                }
            }
            Rule::WeekdayOf => {
                self.time.have_relative = true;
                self.time.relative.have_special_relative = true;
                let (i, behavior) = p.get_relative_text();
                p.eat_spaces();
                if i > 0 {
                    self.time.relative.special_type = SPECIAL_DAY_OF_WEEK_IN_MONTH;
                    self.set_relative(&mut p, i, 1, false);
                } else {
                    self.time.relative.special_type = SPECIAL_LAST_DAY_OF_WEEK_IN_MONTH;
                    self.set_relative(&mut p, i, behavior, false);
                }
            }
            Rule::Time12 => {
                self.have_time()?;
                self.time.h = p.get_nr(2);
                if matches!(p.cur(), b':' | b'.') {
                    self.time.i = p.get_nr(2);
                    if matches!(p.cur(), b':' | b'.') {
                        self.time.s = p.get_nr(2);
                    }
                }
                p.eat_spaces();
                self.time.h += p.meridian(self.time.h);
            }
            Rule::Mssqltime => {
                self.have_time()?;
                self.time.h = p.get_nr(2);
                self.time.i = p.get_nr(2);
                if matches!(p.cur(), b':' | b'.') {
                    self.time.s = p.get_nr(2);
                    if matches!(p.cur(), b':' | b'.') {
                        self.time.us = p.get_frac_nr();
                    }
                }
                p.eat_spaces();
                self.time.h += p.meridian(self.time.h);
            }
            Rule::Time24 => {
                self.have_time()?;
                self.time.h = p.get_nr(2);
                if matches!(p.cur(), b':' | b'.') {
                    self.time.i = p.get_nr(2);
                    if matches!(p.cur(), b':' | b'.') {
                        self.time.s = p.get_nr(2);
                        if p.cur() == b'.' {
                            self.time.us = p.get_frac_nr();
                        }
                    }
                }
                if p.cur() != 0 {
                    self.zone(&mut p);
                }
            }
            Rule::Gnunocolon => {
                match self.time.have_time {
                    0 => {
                        self.time.h = p.get_nr(2);
                        self.time.i = p.get_nr(2);
                        self.time.s = 0;
                    }
                    1 => self.time.y = p.get_nr(4),
                    _ => {
                        self.error("Double time specification");
                        return Err(Abort::Stop);
                    }
                }
                self.time.have_time += 1;
            }
            Rule::Iso8601nocolon => {
                self.have_time()?;
                self.time.h = p.get_nr(2);
                self.time.i = p.get_nr(2);
                self.time.s = p.get_nr(2);
                if p.cur() != 0 {
                    self.zone(&mut p);
                }
            }
            Rule::American => {
                self.have_date()?;
                self.time.m = p.get_nr(2);
                self.time.d = p.get_nr(2);
                if p.cur() == b'/' {
                    let (y, len) = p.get_nr_ex(4);
                    self.time.y = process_year(y, len);
                }
            }
            Rule::IsoDate4 => {
                self.have_date()?;
                self.time.y = self.signed(&mut p, 4);
                self.time.m = p.get_nr(2);
                self.time.d = p.get_nr(2);
            }
            Rule::IsoDate2 | Rule::Gnudateshort => {
                self.have_date()?;
                let (y, len) = p.get_nr_ex(4);
                self.time.m = p.get_nr(2);
                self.time.d = p.get_nr(2);
                self.time.y = process_year(y, len);
            }
            Rule::IsoDateX => {
                self.have_date()?;
                self.time.y = self.signed(&mut p, 19);
                self.time.m = p.get_nr(2);
                self.time.d = p.get_nr(2);
            }
            Rule::Gnudateshorter => {
                self.have_date()?;
                let (y, len) = p.get_nr_ex(4);
                self.time.m = p.get_nr(2);
                self.time.d = 1;
                self.time.y = process_year(y, len);
            }
            Rule::Datefull => {
                self.have_date()?;
                self.time.d = p.get_nr(2);
                p.skip_day_suffix();
                self.time.m = p.get_month();
                let (y, len) = p.get_nr_ex(4);
                self.time.y = process_year(y, len);
            }
            Rule::Pointeddate4 => {
                self.have_date()?;
                self.time.d = p.get_nr(2);
                self.time.m = p.get_nr(2);
                self.time.y = p.get_nr(4);
            }
            Rule::Pointeddate2 => {
                self.have_date()?;
                self.time.d = p.get_nr(2);
                self.time.m = p.get_nr(2);
                let (y, len) = p.get_nr_ex(2);
                self.time.y = process_year(y, len);
            }
            Rule::Datenoday => {
                self.have_date()?;
                self.time.m = p.get_month();
                let (y, len) = p.get_nr_ex(4);
                self.time.d = 1;
                self.time.y = process_year(y, len);
            }
            Rule::Datenodayrev => {
                self.have_date()?;
                let (y, len) = p.get_nr_ex(4);
                self.time.m = p.get_month();
                self.time.d = 1;
                self.time.y = process_year(y, len);
            }
            Rule::Datetextual | Rule::Pgtextshort => {
                self.have_date()?;
                self.time.m = p.get_month();
                self.time.d = p.get_nr(2);
                let (y, len) = p.get_nr_ex(4);
                self.time.y = process_year(y, len);
            }
            Rule::Datenoyearrev => {
                self.have_date()?;
                self.time.d = p.get_nr(2);
                p.skip_day_suffix();
                self.time.m = p.get_month();
            }
            Rule::Datenocolon => {
                self.have_date()?;
                self.time.y = p.get_nr(4);
                self.time.m = p.get_nr(2);
                self.time.d = p.get_nr(2);
            }
            Rule::Xmlrpc => {
                self.have_time()?;
                self.have_date()?;
                self.time.y = p.get_nr(4);
                self.time.m = p.get_nr(2);
                self.time.d = p.get_nr(2);
                self.time.h = p.get_nr(2);
                self.time.i = p.get_nr(2);
                self.time.s = p.get_nr(2);
                if p.cur() == b'.' {
                    self.time.us = p.get_frac_nr();
                    if p.cur() != 0 {
                        self.zone(&mut p);
                    }
                }
            }
            Rule::Pgydotd => {
                self.have_date()?;
                let (y, len) = p.get_nr_ex(4);
                self.time.d = p.get_nr(3);
                self.time.m = 1;
                self.time.y = process_year(y, len);
            }
            Rule::Isoweekday | Rule::Isoweek => {
                self.have_date()?;
                self.time.have_relative = true;
                self.time.y = p.get_nr(4);
                let w = p.get_nr(2);
                let d = if rule == Rule::Isoweekday { p.get_nr(1) } else { 1 };
                self.time.m = 1;
                self.time.d = 1;
                self.time.relative.d = daynr_from_weeknr(self.time.y, w, d);
            }
            Rule::Pgtextreverse => {
                self.have_date()?;
                let (y, len) = p.get_nr_ex(4);
                self.time.m = p.get_month();
                self.time.d = p.get_nr(2);
                self.time.y = process_year(y, len);
            }
            Rule::Clf => {
                self.have_time()?;
                self.have_date()?;
                self.time.d = p.get_nr(2);
                self.time.m = p.get_month();
                self.time.y = p.get_nr(4);
                self.time.h = p.get_nr(2);
                self.time.i = p.get_nr(2);
                self.time.s = p.get_nr(2);
                p.eat_spaces();
                self.zone(&mut p);
            }
            Rule::Year4 => self.time.y = p.get_nr(4),
            Rule::Ago => {
                let r = &mut self.time.relative;
                r.y = -r.y;
                r.m = -r.m;
                r.d = -r.d;
                r.h = -r.h;
                r.i = -r.i;
                r.s = -r.s;
                r.weekday = -r.weekday;
                if r.weekday == 0 {
                    r.weekday = -7;
                }
                if r.have_special_relative && r.special_type == super::time::SPECIAL_WEEKDAY {
                    r.special_amount = -r.special_amount;
                }
            }
            Rule::Daytext => {
                self.time.have_relative = true;
                self.time.relative.have_weekday_relative = true;
                self.unhave_time();
                if let Some((_, mult)) = p.lookup_relunit() {
                    self.time.relative.weekday = mult;
                }
                if self.time.relative.weekday_behavior != 2 {
                    self.time.relative.weekday_behavior = 1;
                }
            }
            Rule::Relativetextweek => {
                self.time.have_relative = true;
                while p.cur() != 0 {
                    let (i, behavior) = p.get_relative_text();
                    p.eat_spaces();
                    self.set_relative(&mut p, i, behavior, false);
                    self.time.relative.weekday_behavior = 2;
                    if !self.time.relative.have_weekday_relative {
                        self.time.have_relative = true;
                        self.time.relative.have_weekday_relative = true;
                        self.time.relative.weekday = 1;
                    }
                }
            }
            Rule::Relativetext => {
                self.time.have_relative = true;
                while p.cur() != 0 {
                    let (i, behavior) = p.get_relative_text();
                    p.eat_spaces();
                    self.set_relative(&mut p, i, behavior, false);
                }
            }
            Rule::Monthtext => {
                self.have_date()?;
                self.time.m = p.lookup_month();
            }
            Rule::Tz => {
                self.have_tz()?;
                p.eat_spaces();
                self.zone(&mut p);
            }
            Rule::DateShortTime12 | Rule::DateShortTime => {
                self.have_date()?;
                self.time.m = p.get_month();
                self.time.d = p.get_nr(2);
                self.have_time()?;
                self.time.h = p.get_nr(2);
                self.time.i = p.get_nr(2);
                if rule == Rule::DateShortTime12 {
                    if matches!(p.cur(), b':' | b'.') {
                        self.time.s = p.get_nr(2);
                        if p.cur() == b'.' {
                            self.time.us = p.get_frac_nr();
                        }
                    }
                    self.time.h += p.meridian(self.time.h);
                } else {
                    if p.cur() == b':' {
                        self.time.s = p.get_nr(2);
                        if p.cur() == b'.' {
                            self.time.us = p.get_frac_nr();
                        }
                    }
                    if p.cur() != 0 {
                        self.zone(&mut p);
                    }
                }
            }
            Rule::Relative => {
                self.time.have_relative = true;
                while p.cur() != 0 {
                    let i = self.signed(&mut p, 24);
                    p.eat_spaces();
                    self.set_relative(&mut p, i, 1, true);
                }
            }
            Rule::Any => self.error("Unexpected character"),
        }
        Ok(())
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

pub fn strtotime(input: &str) -> (Time, Errors) {
    let bytes = input.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    if end > 0 {
        while start < end && is_space(bytes[start]) {
            start += 1;
        }
        while end > start + 1 && is_space(bytes[end - 1]) {
            end -= 1;
        }
    }
    let mut scanner = Scanner { time: Time::unset(), errors: Errors::default(), tok: 0, tok_char: 0 };
    if end <= start {
        scanner.error("Empty string");
        scanner.time.dst = UNSET;
        scanner.time.z = UNSET;
        return (scanner.time, scanner.errors);
    }
    let text = &bytes[start..end];
    let mut hay = text.to_vec();
    hay.extend(std::iter::repeat_n(0u8, 40));
    let mut pos = 0;
    while pos < text.len() {
        let (rule, len) = longest(&hay, pos);
        scanner.tok = pos;
        scanner.tok_char = hay[pos];
        let _ = scanner.act(rule, &hay[pos..pos + len]);
        pos += len;
    }
    scanner.tok = text.len() + 1;
    scanner.tok_char = 0;
    if scanner.time.have_time != 0 && !valid_time(scanner.time.h, scanner.time.i, scanner.time.s) {
        scanner.warning("The parsed time was invalid");
    }
    if scanner.time.have_date != 0 && !valid_date(scanner.time.y, scanner.time.m, scanner.time.d) {
        scanner.warning("The parsed date was invalid");
    }
    (scanner.time, scanner.errors)
}

pub fn parse_zone_name(name: &str) -> Option<(Time, bool)> {
    let mut buf = name.as_bytes().to_vec();
    buf.push(0);
    let mut p = Ptr::new(&buf);
    let mut t = Time::default();
    let (z, found) = p.parse_zone(&mut t);
    t.z = z;
    let complete = p.cur() == 0 && p.i >= name.len();
    if !found {
        return None;
    }
    Some((t, complete))
}
