use indexmap::IndexMap;

use crate::Value;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Int(i64),
    Str(String),
}

impl Key {
    pub fn from_value(value: &Value) -> Key {
        match value {
            Value::Int(i) => Key::Int(*i),
            Value::Bool(b) => Key::Int(i64::from(*b)),
            Value::Float(f) => Key::Int(*f as i64),
            Value::Null => Key::Str(String::new()),
            Value::Str(s) => Key::from_str(s),
            other => Key::Str(other.to_php_string()),
        }
    }

    pub fn from_str(s: &str) -> Key {
        let canonical = !s.is_empty()
            && (s == "0" || !s.starts_with('0') && !s.starts_with("-0"))
            && s != "-"
            && s.strip_prefix('-').unwrap_or(s).bytes().all(|b| b.is_ascii_digit());
        match canonical.then(|| s.parse::<i64>().ok()).flatten() {
            Some(i) => Key::Int(i),
            None => Key::Str(s.to_owned()),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Key::Int(i) => Value::Int(*i),
            Key::Str(s) => Value::Str(s.clone()),
        }
    }
}

impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Key::Int(i) => write!(f, "{i}"),
            Key::Str(s) => f.write_str(s),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Array {
    entries: IndexMap<Key, Value>,
    next: i64,
    pos: usize,
}

impl Array {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, key: &Value) -> Option<&Value> {
        self.entries.get(&Key::from_value(key))
    }

    pub fn get_key(&self, key: &Key) -> Option<&Value> {
        self.entries.get(key)
    }

    pub fn get_key_mut(&mut self, key: &Key) -> Option<&mut Value> {
        self.entries.get_mut(key)
    }

    pub fn get_mut(&mut self, key: &Value) -> Option<&mut Value> {
        self.entries.get_mut(&Key::from_value(key))
    }

    pub fn entry_mut(&mut self, key: &Value) -> &mut Value {
        let key = Key::from_value(key);
        self.bump(&key);
        self.entries.entry(key).or_insert(Value::Null)
    }

    pub fn contains_key(&self, key: &Value) -> bool {
        self.entries.contains_key(&Key::from_value(key))
    }

    pub fn insert(&mut self, key: Value, value: Value) {
        self.insert_key(Key::from_value(&key), value);
    }

    pub fn insert_key(&mut self, key: Key, value: Value) {
        self.bump(&key);
        self.entries.insert(key, value);
    }

    pub fn push(&mut self, value: Value) {
        let key = Key::Int(self.next);
        self.next += 1;
        self.entries.insert(key, value);
    }

    pub fn push_mut(&mut self) -> &mut Value {
        let key = Key::Int(self.next);
        self.next += 1;
        self.entries.entry(key).or_insert(Value::Null)
    }

    pub fn remove(&mut self, key: &Value) -> Option<Value> {
        let key = Key::from_value(key);
        let index = self.entries.get_index_of(&key)?;
        if index < self.pos {
            self.pos -= 1;
        }
        self.entries.shift_remove(&key)
    }

    pub fn pointer(&self) -> usize {
        self.pos
    }

    pub fn set_pointer(&mut self, pos: usize) {
        self.pos = pos;
    }

    pub fn entry_at(&self, index: usize) -> Option<(&Key, &Value)> {
        self.entries.get_index(index)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&Key, &Value)> + ExactSizeIterator {
        self.entries.iter()
    }

    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.entries.keys()
    }

    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.entries.values()
    }

    pub fn is_list(&self) -> bool {
        self.entries
            .keys()
            .enumerate()
            .all(|(i, k)| *k == Key::Int(i as i64))
    }

    pub fn first(&self) -> Option<(&Key, &Value)> {
        self.entries.first()
    }

    pub fn last(&self) -> Option<(&Key, &Value)> {
        self.entries.last()
    }

    pub fn pop(&mut self) -> Option<Value> {
        let value = self.entries.pop().map(|(_, v)| v);
        self.next = self.max_int_key().map_or(0, |m| m + 1);
        self.pos = 0;
        value
    }

    pub fn shift(&mut self) -> Option<Value> {
        let value = self.entries.shift_remove_index(0).map(|(_, v)| v);
        *self = self.renumbered();
        value
    }

    pub fn renumbered(&self) -> Array {
        let mut out = Array::new();
        for (k, v) in &self.entries {
            match k {
                Key::Int(_) => out.push(v.clone()),
                Key::Str(_) => out.insert_key(k.clone(), v.clone()),
            }
        }
        out
    }

    pub fn from_values(values: impl IntoIterator<Item = Value>) -> Self {
        let mut out = Array::new();
        for v in values {
            out.push(v);
        }
        out
    }

    pub fn from_pairs(pairs: impl IntoIterator<Item = (Key, Value)>) -> Self {
        let mut out = Array::new();
        for (k, v) in pairs {
            out.insert_key(k, v);
        }
        out
    }

    pub fn sort_by(&mut self, mut compare: impl FnMut(&(Key, Value), &(Key, Value)) -> std::cmp::Ordering) {
        let mut pairs: Vec<(Key, Value)> = self.entries.drain(..).collect();
        pairs.sort_by(|a, b| compare(a, b));
        self.entries = pairs.into_iter().collect();
        self.pos = 0;
    }

    fn bump(&mut self, key: &Key) {
        if let Key::Int(i) = key {
            let first_int = !self.entries.keys().any(|k| matches!(k, Key::Int(_)));
            if first_int || *i >= self.next {
                self.next = i.saturating_add(1);
            }
        }
    }

    fn max_int_key(&self) -> Option<i64> {
        self.entries
            .keys()
            .filter_map(|k| match k {
                Key::Int(i) => Some(*i),
                Key::Str(_) => None,
            })
            .max()
    }
}

impl FromIterator<(Key, Value)> for Array {
    fn from_iter<T: IntoIterator<Item = (Key, Value)>>(iter: T) -> Self {
        Self::from_pairs(iter)
    }
}
