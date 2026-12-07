//! A mod's saved values: `key = value` lines in a file of the mod's data
//! folder ([`crate::Mod::data_dir`]), read when opened and written whole on
//! each [`Store::save`]. For positions, money, a character's state.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::{Mod, Vector3};

pub struct Store {
    path: PathBuf,
    values: BTreeMap<String, String>,
    changed: bool,
}

impl Store {
    /// The store `name` (a file `<name>.txt` in the mod's data folder), with
    /// what was saved in it.
    pub fn open(m: &Mod, name: &str) -> Store {
        let file: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        let path = m.data_dir().join(format!("{file}.txt"));
        let values = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once(" = ").map(|(k, v)| (unescape(k), unescape(v))))
            .collect();
        Store { path, values, changed: false }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
    pub fn get_parsed<T: std::str::FromStr>(&self, key: &str) -> Option<T> {
        self.get(key)?.parse().ok()
    }
    pub fn get_vector(&self, key: &str) -> Option<Vector3> {
        let mut it = self.get(key)?.split(',').map(|v| v.trim().parse::<f32>());
        Some(Vector3::new(it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?))
    }

    pub fn set(&mut self, key: &str, value: impl ToString) {
        let value = value.to_string();
        if self.values.get(key) != Some(&value) {
            self.values.insert(key.to_owned(), value);
            self.changed = true;
        }
    }
    pub fn set_vector(&mut self, key: &str, v: Vector3) {
        self.set(key, format!("{},{},{}", v.x, v.y, v.z));
    }
    pub fn remove(&mut self, key: &str) {
        self.changed |= self.values.remove(key).is_some();
    }

    /// Keys in order, with their values.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
    /// Keys starting `prefix`, in order.
    pub fn keys_with(&self, prefix: &str) -> Vec<String> {
        self.values.keys().filter(|k| k.starts_with(prefix)).cloned().collect()
    }

    /// Writes the store if it changed (to a file beside it first, then in
    /// place, so a crash leaves the old or the new whole).
    pub fn save(&mut self) -> std::io::Result<()> {
        if !self.changed {
            return Ok(());
        }
        let text: String = self.values.iter().map(|(k, v)| format!("{} = {}\n", escape(k), escape(v))).collect();
        let next = self.path.with_extension("txt.new");
        std::fs::write(&next, text)?;
        std::fs::rename(&next, &self.path)?;
        self.changed = false;
        Ok(())
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace(" = ", " \\= ")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_round_trip() {
        for s in ["plain", "a = b", "line\nbreak", "back\\slash"] {
            assert_eq!(unescape(&escape(s)), s);
        }
    }
}
