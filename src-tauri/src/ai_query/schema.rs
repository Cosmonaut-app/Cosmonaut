//! Describes a container's document shape from a handful of sampled documents.
//!
//! The model writes a far better query when it knows the real field names, so
//! a few documents are read and reduced to their paths and value types. Only
//! the shape leaves the machine: values are never copied into the summary.

use std::collections::{BTreeMap, BTreeSet};

/// System properties the model has no use for. `_ts` and `id` stay: both are
/// indexed and both are common filters.
const IGNORED_SYSTEM_FIELDS: [&str; 5] = ["_rid", "_self", "_etag", "_attachments", "_lsn"];

/// How deep nested objects are followed. Deeper paths are rarely queried and
/// would crowd out the ones that are.
const MAX_DEPTH: usize = 5;

/// The most fields reported. A wide container would otherwise blow up the
/// prompt without making the answer any better.
pub const MAX_FIELDS: usize = 200;

/// One property path seen across the sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSummary {
    /// The path as a query accessor, e.g. `c.address.city` or `c.items[].sku`.
    pub path: String,
    /// Every value type seen at this path, sorted for stable output.
    pub types: BTreeSet<&'static str>,
    /// How many sampled documents contained the path.
    pub present_in: usize,
}

/// The document shape of a container, as far as the sample shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SchemaSummary {
    pub sampled_documents: usize,
    pub fields: Vec<FieldSummary>,
    /// Whether fields were dropped to stay under [`MAX_FIELDS`].
    pub truncated: bool,
}

/// Builds the shape summary for a set of sampled documents.
pub fn infer_schema(documents: &[serde_json::Value]) -> SchemaSummary {
    let mut fields: BTreeMap<String, (BTreeSet<&'static str>, usize)> = BTreeMap::new();

    for document in documents {
        let Some(object) = document.as_object() else {
            continue;
        };
        // A path that occurs twice in one document (inside an array of objects)
        // still counts that document once.
        let mut seen_here: BTreeMap<String, BTreeSet<&'static str>> = BTreeMap::new();
        for (key, value) in object {
            if IGNORED_SYSTEM_FIELDS.contains(&key.as_str()) {
                continue;
            }
            collect(&accessor("c", key), value, 1, &mut seen_here);
        }
        for (path, types) in seen_here {
            let entry = fields.entry(path).or_default();
            entry.0.extend(types);
            entry.1 += 1;
        }
    }

    let truncated = fields.len() > MAX_FIELDS;
    let mut fields: Vec<FieldSummary> = fields
        .into_iter()
        .map(|(path, (types, present_in))| FieldSummary {
            path,
            types,
            present_in,
        })
        .collect();
    if truncated {
        // Keep the fields most documents have; those are the ones worth querying.
        fields.sort_by(|a, b| b.present_in.cmp(&a.present_in).then(a.path.cmp(&b.path)));
        fields.truncate(MAX_FIELDS);
        fields.sort_by(|a, b| a.path.cmp(&b.path));
    }

    SchemaSummary {
        sampled_documents: documents.iter().filter(|d| d.is_object()).count(),
        fields,
        truncated,
    }
}

fn collect(
    path: &str,
    value: &serde_json::Value,
    depth: usize,
    out: &mut BTreeMap<String, BTreeSet<&'static str>>,
) {
    out.entry(path.to_string())
        .or_default()
        .insert(type_name(value));

    if depth >= MAX_DEPTH {
        return;
    }

    match value {
        serde_json::Value::Object(object) => {
            for (key, child) in object {
                collect(&accessor(path, key), child, depth + 1, out);
            }
        }
        serde_json::Value::Array(items) => {
            let element_path = format!("{path}[]");
            for item in items {
                collect(&element_path, item, depth + 1, out);
            }
        }
        _ => {}
    }
}

/// Extends a path by one property, quoting names that are not identifiers.
fn accessor(parent: &str, key: &str) -> String {
    if is_identifier(key) {
        format!("{parent}.{key}")
    } else {
        format!(
            "{parent}[\"{}\"]",
            key.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }
}

fn is_identifier(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {
            chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        _ => false,
    }
}

fn type_name(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "boolean",
        serde_json::Value::Number(_) => "number",
        // Dates are stored as strings in Cosmos DB, and knowing which strings
        // are dates is what lets the model write a range filter on them.
        serde_json::Value::String(text) if looks_like_iso_datetime(text) => "datetime string",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

/// `2026-10-02` or `2026-10-02T08:30:00Z`, which sort correctly as strings.
fn looks_like_iso_datetime(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return false;
    }
    let date_shape = bytes[..10].iter().enumerate().all(|(i, b)| match i {
        4 | 7 => *b == b'-',
        _ => b.is_ascii_digit(),
    });
    date_shape && (bytes.len() == 10 || bytes[10] == b'T' || bytes[10] == b' ')
}

impl SchemaSummary {
    /// The summary as prompt lines: `c.status: string (20/20)`.
    pub fn describe(&self) -> String {
        if self.fields.is_empty() {
            return "No documents could be sampled, so field names are unknown.".to_string();
        }
        let mut lines: Vec<String> = self
            .fields
            .iter()
            .map(|field| {
                let types: Vec<&str> = field.types.iter().copied().collect();
                format!(
                    "{}: {} ({}/{})",
                    field.path,
                    types.join(" | "),
                    field.present_in,
                    self.sampled_documents
                )
            })
            .collect();
        if self.truncated {
            lines.push(format!(
                "(only the {MAX_FIELDS} most common fields are listed)"
            ));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn field<'a>(schema: &'a SchemaSummary, path: &str) -> &'a FieldSummary {
        schema
            .fields
            .iter()
            .find(|f| f.path == path)
            .unwrap_or_else(|| panic!("missing field {path}: {:?}", schema.fields))
    }

    #[test]
    fn records_paths_types_and_presence() {
        let schema = infer_schema(&[
            json!({"id": "1", "status": "open", "total": 12.5, "address": {"city": "Kyiv"}}),
            json!({"id": "2", "status": null, "address": {"city": "Lviv", "zip": "79000"}}),
        ]);

        assert_eq!(schema.sampled_documents, 2);
        assert_eq!(field(&schema, "c.id").present_in, 2);
        assert_eq!(
            field(&schema, "c.status").types,
            BTreeSet::from(["string", "null"])
        );
        assert_eq!(field(&schema, "c.total").present_in, 1);
        assert_eq!(field(&schema, "c.address.city").present_in, 2);
        assert_eq!(field(&schema, "c.address.zip").present_in, 1);
    }

    #[test]
    fn never_copies_values() {
        let schema = infer_schema(&[json!({"email": "secret@example.com", "pin": 1234})]);
        let described = schema.describe();
        assert!(!described.contains("secret@example.com"));
        assert!(!described.contains("1234"));
    }

    #[test]
    fn skips_system_fields_but_keeps_ts() {
        let schema = infer_schema(&[json!({
            "id": "1", "_rid": "x", "_self": "x", "_etag": "x", "_attachments": "x", "_ts": 1
        })]);
        let paths: Vec<&str> = schema.fields.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["c._ts", "c.id"]);
    }

    #[test]
    fn describes_array_elements_and_counts_each_document_once() {
        let schema = infer_schema(&[json!({
            "items": [{"sku": "a"}, {"sku": "b"}],
            "tags": ["x", "y"]
        })]);
        assert_eq!(field(&schema, "c.items").types, BTreeSet::from(["array"]));
        assert_eq!(field(&schema, "c.items[].sku").present_in, 1);
        assert_eq!(field(&schema, "c.tags[]").types, BTreeSet::from(["string"]));
    }

    #[test]
    fn quotes_property_names_that_are_not_identifiers() {
        let schema = infer_schema(&[json!({"first-name": "a", "2fa": true})]);
        let paths: Vec<&str> = schema.fields.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["c[\"2fa\"]", "c[\"first-name\"]"]);
    }

    #[test]
    fn flags_iso_dates() {
        let schema = infer_schema(&[json!({
            "createdAt": "2026-10-02T08:30:00Z",
            "day": "2026-10-02",
            "code": "2026-ABC"
        })]);
        assert_eq!(
            field(&schema, "c.createdAt").types,
            BTreeSet::from(["datetime string"])
        );
        assert_eq!(
            field(&schema, "c.day").types,
            BTreeSet::from(["datetime string"])
        );
        assert_eq!(field(&schema, "c.code").types, BTreeSet::from(["string"]));
    }

    #[test]
    fn stops_at_the_depth_limit() {
        let schema = infer_schema(&[json!({"a": {"b": {"c": {"d": {"e": {"f": 1}}}}}})]);
        assert!(schema.fields.iter().any(|f| f.path == "c.a.b.c.d.e"));
        assert!(!schema.fields.iter().any(|f| f.path == "c.a.b.c.d.e.f"));
    }

    #[test]
    fn keeps_the_most_common_fields_when_truncating() {
        let mut wide = serde_json::Map::new();
        for i in 0..MAX_FIELDS + 10 {
            wide.insert(format!("rare{i:03}"), json!(1));
        }
        let documents = vec![
            serde_json::Value::Object(wide),
            json!({"common": 1}),
            json!({"common": 2}),
        ];

        let schema = infer_schema(&documents);
        assert!(schema.truncated);
        assert_eq!(schema.fields.len(), MAX_FIELDS);
        assert!(schema.fields.iter().any(|f| f.path == "c.common"));
        assert!(schema.describe().contains("most common fields"));
    }

    #[test]
    fn ignores_non_object_documents() {
        let schema = infer_schema(&[json!(42), json!({"id": "1"})]);
        assert_eq!(schema.sampled_documents, 1);
    }

    #[test]
    fn describes_an_empty_sample() {
        assert!(infer_schema(&[]).describe().contains("unknown"));
    }
}
