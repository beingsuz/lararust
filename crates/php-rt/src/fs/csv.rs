use crate::{Array, Value};

pub struct Dialect {
    pub delimiter: u8,
    pub enclosure: u8,
    pub escape: Option<u8>,
}

pub fn parse(first: &str, dialect: &Dialect, mut more: impl FnMut() -> Option<String>) -> Vec<Value> {
    let mut buffer: Vec<u8> = crate::bytes::to_bytes(first).into_owned();
    let mut fields: Vec<Value> = Vec::new();
    let mut at = 0usize;
    let trimmed_len = |b: &[u8]| {
        let mut end = b.len();
        while end > 0 && matches!(b[end - 1], b'\n' | b'\r') {
            end -= 1;
        }
        end
    };
    if trimmed_len(&buffer) == 0 {
        return vec![Value::Null];
    }
    loop {
        let limit = trimmed_len(&buffer);
        let mut probe = at;
        while probe < buffer.len()
            && buffer[probe] != dialect.delimiter
            && (buffer[probe] as char).is_ascii_whitespace()
        {
            probe += 1;
        }
        let mut field: Vec<u8> = Vec::new();
        if probe < buffer.len() && buffer[probe] == dialect.enclosure {
            at = probe + 1;
            loop {
                if at >= buffer.len() {
                    match more() {
                        Some(line) => buffer.extend_from_slice(&crate::bytes::to_bytes(&line)),
                        None => break,
                    }
                    continue;
                }
                let c = buffer[at];
                if Some(c) == dialect.escape && c != dialect.enclosure && at + 1 < buffer.len() {
                    field.push(c);
                    field.push(buffer[at + 1]);
                    at += 2;
                    continue;
                }
                if c == dialect.enclosure {
                    if buffer.get(at + 1) == Some(&dialect.enclosure) {
                        field.push(c);
                        at += 2;
                        continue;
                    }
                    at += 1;
                    break;
                }
                field.push(c);
                at += 1;
            }
            let end = trimmed_len(&buffer);
            while at < end && buffer[at] != dialect.delimiter {
                field.push(buffer[at]);
                at += 1;
            }
        } else {
            let start = at;
            while at < limit && buffer[at] != dialect.delimiter {
                at += 1;
            }
            field.extend_from_slice(&buffer[start..at]);
        }
        fields.push(Value::Str(super::text(field)));
        let end = trimmed_len(&buffer);
        if at < end && buffer[at] == dialect.delimiter {
            at += 1;
            if at >= end {
                fields.push(Value::Str(String::new()));
                break;
            }
            continue;
        }
        break;
    }
    fields
}

pub fn format(fields: &[String], dialect: &Dialect, eol: &str) -> String {
    let mut out = String::new();
    let delimiter = dialect.delimiter as char;
    let enclosure = dialect.enclosure as char;
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            out.push(delimiter);
        }
        let escape = dialect.escape.map(|e| e as char);
        let needs = field.chars().any(|c| {
            c == delimiter || c == enclosure || Some(c) == escape || matches!(c, '\n' | '\r' | '\t' | ' ')
        });
        if !needs {
            out.push_str(field);
            continue;
        }
        out.push(enclosure);
        let mut escaped = false;
        for c in field.chars() {
            if Some(c) == escape {
                escaped = true;
            } else if !escaped && c == enclosure {
                out.push(enclosure);
            } else {
                escaped = false;
            }
            out.push(c);
        }
        out.push(enclosure);
    }
    out.push_str(eol);
    out
}

pub fn to_array(values: Vec<Value>) -> Value {
    Value::from(Array::from_values(values))
}
