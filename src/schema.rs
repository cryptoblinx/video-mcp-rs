//! Shrink generated input schemas before `tools/list`: every session pays for that list
//! in context, whether it calls a tool or not.
//!
//! Drops `$schema`, `format`, `minimum`, `default`, turns `["number","null"]` into `"number"`
//! (optional fields stay optional: they are simply not in `required`), and inlines enum
//! `$defs` as a plain `enum` list.

use serde_json::{Map, Value};

pub fn compact(schema: &Map<String, Value>) -> Map<String, Value> {
    let defs = schema
        .get("$defs")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut v = Value::Object(schema.clone());
    walk(&mut v, &defs);
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn walk(v: &mut Value, defs: &Map<String, Value>) {
    match v {
        Value::Object(m) => {
            for k in ["$schema", "$defs", "format", "minimum", "default"] {
                m.remove(k);
            }
            if let Some(r) = m.remove("$ref").and_then(|r| r.as_str().map(str::to_owned)) {
                let name = r.trim_start_matches("#/$defs/");
                if let Some(values) = defs.get(name).and_then(enum_values) {
                    m.insert("type".into(), Value::String("string".into()));
                    m.insert("enum".into(), Value::Array(values));
                }
            }
            if let Some(Value::Array(types)) = m.get("type") {
                let non_null: Vec<Value> = types.iter().filter(|t| *t != "null").cloned().collect();
                if non_null.len() == 1 {
                    m.insert("type".into(), non_null[0].clone());
                }
            }
            for child in m.values_mut() {
                walk(child, defs);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|c| walk(c, defs)),
        _ => {}
    }
}

/// `enum: ["a", "b"]` or `oneOf: [{const: "a"}, {const: "b"}]` → `["a", "b"]`.
fn enum_values(def: &Value) -> Option<Vec<Value>> {
    if let Some(e) = def.get("enum").and_then(Value::as_array) {
        return Some(e.clone());
    }
    def.get("oneOf")?
        .as_array()?
        .iter()
        .map(|o| o.get("const").cloned())
        .collect()
}
