use std::sync::LazyLock;

use regex::{Captures, Regex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Sqlite,
    MySql,
    Postgres,
}

impl Dialect {
    pub fn of(connection: Option<&str>) -> Self {
        match connection {
            Some("mysql" | "mariadb") => Dialect::MySql,
            Some("pgsql") => Dialect::Postgres,
            _ => Dialect::Sqlite,
        }
    }

    pub fn rewrite(self, sql: &str) -> String {
        if self == Dialect::Sqlite {
            return sql.to_owned();
        }
        static PRINTF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"printf\('%\.2f', (\w+)\)").expect("regex"));
        static DATETIME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bdatetime\((\w+)\)").expect("regex"));
        static NOW: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"datetime\('now', 'start of day', '([+-])(\d+) days'\)").expect("regex"));
        static JSON_PATH: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"json_extract\((\w+), '\$\[(\d+)\]\.(\w+)'\)").expect("regex"));
        static JSON_LENGTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"json_array_length\((\w+)\)").expect("regex"));
        static EPOCH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"CAST\(strftime\('%s', (\w+)\) AS INTEGER\)").expect("regex"));
        static DERIVED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(FROM \(SELECT count\(\*\) AS \w+ FROM \w+\))").expect("regex"));
        static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\(|,|WHERE |ORDER BY )key\b").expect("regex"));
        let text_type = if self == Dialect::MySql { "CHAR" } else { "TEXT" };
        let mut out = PRINTF
            .replace_all(sql, |c: &Captures| format!("CAST(CAST({} AS DECIMAL(65,2)) AS {text_type})", &c[1]))
            .into_owned();
        out = NOW
            .replace_all(&out, |c: &Captures| {
                let sign = if &c[1] == "-" { "-" } else { "+" };
                match self {
                    Dialect::MySql => format!("(TIMESTAMP(UTC_DATE()) {sign} INTERVAL {} DAY)", &c[2]),
                    _ => format!("(date_trunc('day', now() AT TIME ZONE 'UTC') {sign} interval '{} days')", &c[2]),
                }
            })
            .into_owned();
        out = DATETIME
            .replace_all(&out, |c: &Captures| match self {
                Dialect::MySql => format!("DATE_FORMAT({}, '%Y-%m-%d %H:%i:%s')", &c[1]),
                _ => format!("to_char({}, 'YYYY-MM-DD HH24:MI:SS')", &c[1]),
            })
            .into_owned();
        out = JSON_PATH
            .replace_all(&out, |c: &Captures| match self {
                Dialect::MySql => format!("JSON_UNQUOTE(JSON_EXTRACT({}, '$[{}].{}'))", &c[1], &c[2], &c[3]),
                _ => format!("({}::json -> {} ->> '{}')", &c[1], &c[2], &c[3]),
            })
            .into_owned();
        out = JSON_LENGTH
            .replace_all(&out, |c: &Captures| match self {
                Dialect::MySql => format!("JSON_LENGTH({})", &c[1]),
                _ => format!("json_array_length({}::json)", &c[1]),
            })
            .into_owned();
        out = EPOCH
            .replace_all(&out, |c: &Captures| match self {
                Dialect::MySql => format!("CAST(UNIX_TIMESTAMP({}) AS SIGNED)", &c[1]),
                _ => format!("CAST(extract(epoch from {}) AS BIGINT)", &c[1]),
            })
            .into_owned();
        out = DERIVED.replace_all(&out, "$1 AS counted").into_owned();
        if self == Dialect::MySql {
            static DELETE_ALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"DELETE FROM (\w+)(["']|$)"#).expect("regex"));
            out = DELETE_ALL.replace_all(&out, "DELETE FROM $1 ORDER BY id DESC$2").into_owned();
            out = out.replace(" AS TEXT)", " AS CHAR)");
            out = KEY.replace_all(&out, "$1`key`").into_owned();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Dialect;

    #[test]
    fn rewrites_sqlite_functions_the_cases_use() {
        let sql = "SELECT CAST(key AS TEXT) AS c0, CAST(printf('%.2f', amount) AS TEXT) AS c1, CAST(datetime(expires_at) AS TEXT) AS c2 FROM settings WHERE key LIKE '%_number' ORDER BY key";
        assert_eq!(
            Dialect::MySql.rewrite(sql),
            "SELECT CAST(`key` AS CHAR) AS c0, CAST(CAST(CAST(amount AS DECIMAL(65,2)) AS CHAR) AS CHAR) AS c1, CAST(DATE_FORMAT(expires_at, '%Y-%m-%d %H:%i:%s') AS CHAR) AS c2 FROM settings WHERE `key` LIKE '%_number' ORDER BY `key`"
        );
        assert_eq!(Dialect::Sqlite.rewrite(sql), sql);
        assert_eq!(
            Dialect::MySql.rewrite("SELECT CAST(strftime('%s', last_activity) AS INTEGER) AS n"),
            "SELECT CAST(UNIX_TIMESTAMP(last_activity) AS SIGNED) AS n"
        );
        assert_eq!(
            Dialect::MySql.rewrite(r#"DB::statement("DELETE FROM categories"); DB::statement("DELETE FROM settings WHERE key LIKE 'x'");"#),
            r#"DB::statement("DELETE FROM categories ORDER BY id DESC"); DB::statement("DELETE FROM settings WHERE `key` LIKE 'x'");"#
        );
        assert_eq!(Dialect::MySql.rewrite("INSERT INTO properties (id,name,key,value) VALUES"), "INSERT INTO properties (id,name,`key`,value) VALUES");
        assert_eq!(
            Dialect::Postgres.rewrite("UPDATE services SET expires_at = datetime('now', 'start of day', '-3 days')"),
            "UPDATE services SET expires_at = (date_trunc('day', now() AT TIME ZONE 'UTC') - interval '3 days')"
        );
        assert_eq!(
            Dialect::MySql.rewrite("SELECT CAST(n AS TEXT) AS c0 FROM (SELECT count(*) AS n FROM audits)"),
            "SELECT CAST(n AS CHAR) AS c0 FROM (SELECT count(*) AS n FROM audits) AS counted"
        );
        assert_eq!(
            Dialect::Postgres.rewrite("CAST(json_extract(config_options, '$[0].option_id') AS TEXT)"),
            "CAST((config_options::json -> 0 ->> 'option_id') AS TEXT)"
        );
    }
}
