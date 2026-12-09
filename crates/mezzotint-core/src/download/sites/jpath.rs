//! A tiny JSON path subset for site definitions: `a.b[0].c`, `[*]`, `a[*].b` and `["a.b"]` for a key with a dot.
//! A `JSONPath` crate isn't worth adding for this much.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Key(String),
    Index(usize),
    All,
}

/// Parses a path; the error says what is wrong in plain words.
pub fn parse(p: &str) -> Result<Vec<Step>, String> {
    if p.is_empty() {
        return Err("the path is empty".into());
    }
    let mut steps = Vec::new();
    let mut rest = p;
    let mut first = true;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('[') {
            let (step, after) =
                bracket(r).ok_or_else(|| format!("`{p}` has a `[` that isn't `[*]`, `[0]` or `[\"key\"]`"))?;
            steps.push(step);
            rest = after;
        } else {
            let r = if first {
                rest
            } else {
                rest.strip_prefix('.')
                    .ok_or_else(|| format!("`{p}` needs a `.` before each key"))?
            };
            let end = r.find(['.', '[']).unwrap_or(r.len());
            if end == 0 {
                return Err(format!("`{p}` has an empty key"));
            }
            if r[..end].contains([']', '"']) {
                return Err(format!("`{p}` has a stray `]` or `\"`: quote such a key as [\"key\"]"));
            }
            steps.push(Step::Key(r[..end].to_string()));
            rest = &r[end..];
        }
        first = false;
    }
    Ok(steps)
}

/// One `[…]` after its `[`: the step and what follows the `]`.
fn bracket(r: &str) -> Option<(Step, &str)> {
    if let Some(after) = r.strip_prefix("*]") {
        return Some((Step::All, after));
    }
    if let Some(q) = r.strip_prefix('"') {
        let end = q.find('"')?;
        let after = q[end + 1..].strip_prefix(']')?;
        return Some((Step::Key(q[..end].to_string()), after));
    }
    let end = r.find(']')?;
    let digits = &r[..end];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((Step::Index(digits.parse().ok()?), &r[end + 1..]))
}

/// Every value the path reaches. `All` fans out over an array's items (or an object's values); a missing key, an
/// index past the end or a wrong type gives nothing.
#[must_use]
pub fn select<'a>(v: &'a Value, path: &[Step]) -> Vec<&'a Value> {
    let mut now = vec![v];
    for step in path {
        now = now
            .into_iter()
            .flat_map(|v| -> Vec<&Value> {
                match (step, v) {
                    (Step::Key(k), Value::Object(m)) => m.get(k).into_iter().collect(),
                    (Step::Index(i), Value::Array(a)) => a.get(*i).into_iter().collect(),
                    (Step::All, Value::Array(a)) => a.iter().collect(),
                    (Step::All, Value::Object(m)) => m.values().collect(),
                    _ => Vec::new(),
                }
            })
            .collect();
    }
    now
}

/// A value as text: strings (not empty ones), and numbers as integers when they are whole (ids often come as
/// `12.0`). Anything else is nothing.
#[must_use]
pub fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                return Some(n.to_string());
            }
            let f = n.as_f64()?;
            #[allow(clippy::cast_possible_truncation)]
            let whole = (f.fract() == 0.0 && f.abs() < 9e15).then(|| (f as i64).to_string());
            Some(whole.unwrap_or_else(|| n.to_string()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Step, parse, select, text};
    use proptest::prelude::*;
    use serde_json::{Value, json};

    fn texts(v: &Value, p: &str) -> Vec<String> {
        select(v, &parse(p).unwrap_or_else(|e| panic!("{e}")))
            .into_iter()
            .map(|v| text(v).unwrap_or_else(|| v.to_string()))
            .collect()
    }

    #[test]
    fn jpath_table() {
        let v = json!({
            "a": { "b": [ { "c": 1 }, { "c": "two" } ] },
            "photos": [ { "id": 7, "u": "x" }, { "id": 8.0 }, { "u": "z" } ],
            "a.b": "dotted",
            "s": "str"
        });
        assert_eq!(texts(&v, "a.b[0].c"), ["1"]);
        assert_eq!(texts(&v, "a.b[1].c"), ["two"]);
        assert_eq!(texts(&v, "a.b[*].c"), ["1", "two"]);
        assert_eq!(texts(&v, "photos[*].u"), ["x", "z"]);
        assert_eq!(texts(&v, "photos[*].id"), ["7", "8"]);
        assert_eq!(texts(&json!([[1, 2], [3]]), "[*][*]"), ["1", "2", "3"]);
        assert_eq!(texts(&json!([5, 6]), "[1]"), ["6"]);
        assert_eq!(texts(&v, "missing.key"), Vec::<String>::new());
        assert_eq!(texts(&v, "a.b[9]"), Vec::<String>::new());
        // a wrong type: a key on a string, an index on an object
        assert_eq!(texts(&v, "s.x"), Vec::<String>::new());
        assert_eq!(texts(&v, "a[0]"), Vec::<String>::new());
        assert_eq!(texts(&v, "[\"a.b\"]"), ["dotted"]);
        assert_eq!(
            parse("a[\"x.y\"].z"),
            Ok(vec![
                Step::Key("a".into()),
                Step::Key("x.y".into()),
                Step::Key("z".into())
            ])
        );
        for bad in ["", ".a", "a.", "a..b", "a[", "a[x]", "a[-1]", "a[\"x]", "a]b", "a[*]b"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert_eq!(text(&json!(1.5)), Some("1.5".into()));
        assert_eq!(text(&json!("")), None);
        assert_eq!(text(&json!(true)), None);
    }

    fn any_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            any::<f64>().prop_map(Value::from),
            "[a-c.]{0,3}".prop_map(Value::from),
        ];
        leaf.prop_recursive(4, 32, 4, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
                prop::collection::btree_map("[a-c.]{1,3}", inner, 0..4)
                    .prop_map(|m| Value::Object(m.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #[test]
        fn jpath_never_panics(v in any_json(), p in "[a-c.*\\[\\]0-9\"]{0,12}") {
            if let Ok(path) = parse(&p) {
                for hit in select(&v, &path) {
                    let _ = text(hit);
                }
            }
        }
    }
}
