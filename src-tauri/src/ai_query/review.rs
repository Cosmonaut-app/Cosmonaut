//! Checks a generated query against the container it will run on.
//!
//! A model can be told what makes a query cheap, but it cannot be relied on to
//! follow every rule, and it never sees the indexing policy as precisely as
//! the code does. Whatever it returns is read back here, and the user is told
//! plainly where the RU will go.

use serde::Serialize;

use super::container::{accessor_to_path, ContainerFacts};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteSeverity {
    /// Something the query does right, worth knowing it is deliberate.
    Good,
    Info,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewNote {
    pub severity: NoteSeverity,
    /// Stable identifier, so the UI and tests do not match on wording.
    pub code: &'static str,
    pub message: String,
}

impl ReviewNote {
    fn new(severity: NoteSeverity, code: &'static str, message: String) -> Self {
        Self {
            severity,
            code,
            message,
        }
    }
}

/// Reviews `query` for the container described by `facts`.
///
/// `partition_key_value` is the value the query will be scoped to when run,
/// if any.
pub fn review(
    query: &str,
    facts: &ContainerFacts,
    partition_key_value: Option<&str>,
) -> Vec<ReviewNote> {
    let text = mask_string_literals(query);
    let upper = text.to_uppercase();
    let where_clause = clause(
        &text,
        &upper,
        " WHERE ",
        &[" GROUP BY ", " ORDER BY ", " OFFSET "],
    );
    let order_clause = clause(&text, &upper, " ORDER BY ", &[" OFFSET "]);
    let mut notes = Vec::new();

    if facts.indexing_mode == "none" {
        notes.push(ReviewNote::new(
            NoteSeverity::Warning,
            "indexing_disabled",
            "Indexing is turned off on this container, so every filter scans every document."
                .to_string(),
        ));
    }

    review_partition_scope(&mut notes, facts, where_clause, partition_key_value);

    let mut flagged = Vec::new();
    for accessor in where_clause.map(accessors).unwrap_or_default() {
        if let Some(path) = accessor_to_path(&accessor) {
            if facts.indexing_mode != "none" && !facts.is_indexed(&path) && !flagged.contains(&path)
            {
                notes.push(ReviewNote::new(
                    NoteSeverity::Warning,
                    "unindexed_filter",
                    format!(
                        "{accessor} is excluded from the index, so filtering on it reads every \
                         document in scope."
                    ),
                ));
                flagged.push(path);
            }
        }
    }

    if let Some(order_clause) = order_clause {
        review_order_by(&mut notes, facts, order_clause);
    }

    if let Some(where_upper) = where_clause.map(str::to_uppercase) {
        if ["LOWER(", "UPPER("]
            .iter()
            .any(|f| contains_function(&where_upper, f))
        {
            notes.push(ReviewNote::new(
                NoteSeverity::Warning,
                "function_on_filter",
                "LOWER/UPPER around a filtered property stops the index from being used. \
                 STRINGEQUALS(c.field, 'value', true) compares without case and keeps the index."
                    .to_string(),
            ));
        }
        if ["CONTAINS(", "ENDSWITH(", "REGEXMATCH("]
            .iter()
            .any(|f| contains_function(&where_upper, f))
        {
            notes.push(ReviewNote::new(
                NoteSeverity::Info,
                "substring_scan",
                "CONTAINS, ENDSWITH and RegexMatch scan the index instead of seeking it. \
                 STARTSWITH is cheaper when a prefix is enough."
                    .to_string(),
            ));
        }
    }

    let select_all = upper.trim_start().starts_with("SELECT *");
    let has_top = upper.trim_start().starts_with("SELECT TOP ");
    if select_all && where_clause.is_none() && !has_top {
        notes.push(ReviewNote::new(
            NoteSeverity::Info,
            "unbounded_read",
            "Reads whole documents with no filter. Results are capped by Max items, but each page \
             still costs RU; a filter or TOP keeps it small."
                .to_string(),
        ));
    }

    notes
}

fn review_partition_scope(
    notes: &mut Vec<ReviewNote>,
    facts: &ContainerFacts,
    where_clause: Option<&str>,
    partition_key_value: Option<&str>,
) {
    let Some(first_path) = facts.partition_key_paths.first() else {
        return;
    };
    if let Some(value) = partition_key_value {
        notes.push(ReviewNote::new(
            NoteSeverity::Good,
            "single_partition",
            format!("Runs inside one logical partition ({first_path} = '{value}')."),
        ));
        return;
    }

    let filtered: Vec<&String> = facts
        .partition_key_paths
        .iter()
        .filter(|path| where_clause.is_some_and(|w| has_equality_on(w, path)))
        .collect();
    if filtered.first() == Some(&first_path) {
        notes.push(ReviewNote::new(
            NoteSeverity::Good,
            "partition_key_filter",
            format!(
                "Filters on the partition key ({first_path}), so Cosmos DB sends it only to the \
                 partition that holds the data."
            ),
        ));
    } else {
        notes.push(ReviewNote::new(
            NoteSeverity::Info,
            "cross_partition",
            format!(
                "No equality filter on the partition key ({first_path}), so the query runs \
                 against every physical partition. Add one if you know the value."
            ),
        ));
    }
}

fn review_order_by(notes: &mut Vec<ReviewNote>, facts: &ContainerFacts, order_clause: &str) {
    let items: Vec<(String, bool)> = order_clause
        .split(',')
        .filter_map(|item| {
            let mut words = item.split_whitespace();
            let path = accessor_to_path(words.next()?)?;
            let descending = words.next().is_some_and(|w| w.eq_ignore_ascii_case("DESC"));
            Some((path, descending))
        })
        .collect();

    if items.len() > 1 && !facts.has_composite_index(&items) {
        let paths: Vec<&str> = items.iter().map(|(p, _)| p.as_str()).collect();
        notes.push(ReviewNote::new(
            NoteSeverity::Warning,
            "missing_composite_index",
            format!(
                "Sorting by {} needs a composite index on those paths in that order; without one \
                 Cosmos DB rejects the query.",
                paths.join(", ")
            ),
        ));
    } else if facts.indexing_mode != "none" {
        for (path, _) in &items {
            if !facts.is_indexed(path) {
                notes.push(ReviewNote::new(
                    NoteSeverity::Warning,
                    "unindexed_order_by",
                    format!(
                        "{path} is excluded from the index; ORDER BY on it fails until it is \
                         indexed."
                    ),
                ));
            }
        }
    }
}

/// Blanks the contents of single-quoted string literals, so a value such as
/// `'a WHERE b'` cannot be read as syntax. Double quotes are left alone: in
/// `c["first-name"]` they are part of a property accessor.
pub fn mask_string_literals(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    let mut in_literal = false;
    let mut chars = query.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_literal {
            if ch == '\\' {
                chars.next();
                out.push_str("__");
            } else if ch == '\'' {
                in_literal = false;
                out.push(ch);
            } else {
                out.push('_');
            }
        } else {
            if ch == '\'' {
                in_literal = true;
            }
            out.push(if ch.is_whitespace() { ' ' } else { ch });
        }
    }
    out
}

/// The text of a clause, from just after `keyword` up to the first of `ends`.
fn clause<'a>(text: &'a str, upper: &str, keyword: &str, ends: &[&str]) -> Option<&'a str> {
    let start = upper.find(keyword)? + keyword.len();
    let end = ends
        .iter()
        .filter_map(|end| upper[start..].find(end).map(|i| start + i))
        .min()
        .unwrap_or(text.len());
    Some(text[start..end].trim())
}

/// Every `c.…` accessor in a clause, in order of appearance.
fn accessors(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let starts_token =
            i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        let next = bytes.get(i + 1);
        if bytes[i] == b'c' && starts_token && matches!(next, Some(b'.') | Some(b'[')) {
            let mut end = i + 1;
            while end < bytes.len() {
                match bytes[end] {
                    b'.' | b'_' => end += 1,
                    b if b.is_ascii_alphanumeric() => end += 1,
                    b'[' => match text[end..].find(']') {
                        Some(close) => end += close + 1,
                        None => break,
                    },
                    _ => break,
                }
            }
            let accessor = text[i..end].trim_end_matches('.').to_string();
            if !found.contains(&accessor) {
                found.push(accessor);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    found
}

/// Whether the clause compares the property at `path` with `=`.
fn has_equality_on(where_clause: &str, path: &str) -> bool {
    let text = where_clause.as_bytes();
    accessors(where_clause).iter().any(|accessor| {
        if accessor_to_path(accessor).as_deref() != Some(path) {
            return false;
        }
        where_clause
            .match_indices(accessor.as_str())
            .any(|(index, _)| {
                let after = &where_clause[index + accessor.len()..];
                // The match must end the accessor, not be a prefix of a longer one.
                let boundary = text
                    .get(index + accessor.len())
                    .is_none_or(|b| !(b.is_ascii_alphanumeric() || *b == b'_' || *b == b'.'));
                let rest = after.trim_start();
                boundary && rest.starts_with('=') && !rest.starts_with("==")
            })
    })
}

fn contains_function(upper: &str, function: &str) -> bool {
    upper
        .match_indices(function)
        .any(|(index, _)| index == 0 || !upper.as_bytes()[index - 1].is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn facts(policy: serde_json::Value) -> ContainerFacts {
        ContainerFacts::from_container_json(&json!({
            "partitionKey": {"paths": ["/tenantId"]},
            "indexingPolicy": policy
        }))
    }

    fn default_facts() -> ContainerFacts {
        facts(json!({
            "indexingMode": "consistent",
            "includedPaths": [{"path": "/*"}],
            "excludedPaths": [{"path": "/payload/*"}]
        }))
    }

    fn codes(notes: &[ReviewNote]) -> Vec<&'static str> {
        notes.iter().map(|n| n.code).collect()
    }

    #[test]
    fn praises_a_partition_key_filter() {
        let notes = review(
            "SELECT c.id FROM c WHERE c.tenantId = 'acme' AND c.status = 'open'",
            &default_facts(),
            None,
        );
        assert_eq!(codes(&notes), vec!["partition_key_filter"]);
        assert_eq!(notes[0].severity, NoteSeverity::Good);
    }

    #[test]
    fn reports_a_scoped_partition_value() {
        let notes = review(
            "SELECT * FROM c WHERE c.status = 'x'",
            &default_facts(),
            Some("acme"),
        );
        assert_eq!(codes(&notes), vec!["single_partition"]);
        assert!(notes[0].message.contains("acme"));
    }

    #[test]
    fn flags_cross_partition_queries() {
        let notes = review(
            "SELECT c.id FROM c WHERE c.status = 'open'",
            &default_facts(),
            None,
        );
        assert_eq!(codes(&notes), vec!["cross_partition"]);
    }

    #[test]
    fn inequality_on_the_partition_key_is_still_cross_partition() {
        for query in [
            "SELECT c.id FROM c WHERE c.tenantId != 'a'",
            "SELECT c.id FROM c WHERE c.tenantId >= 'a'",
            "SELECT c.id FROM c WHERE c.tenantIdOld = 'a'",
        ] {
            assert_eq!(
                codes(&review(query, &default_facts(), None)),
                vec!["cross_partition"],
                "{query}"
            );
        }
    }

    #[test]
    fn hierarchical_keys_need_the_first_level() {
        let facts = ContainerFacts::from_container_json(&json!({
            "partitionKey": {"paths": ["/tenantId", "/userId"]}
        }));
        let notes = review("SELECT * FROM c WHERE c.userId = 'u1'", &facts, None);
        assert_eq!(codes(&notes), vec!["cross_partition"]);
        let notes = review(
            "SELECT * FROM c WHERE c.tenantId = 't' AND c.userId = 'u1'",
            &facts,
            None,
        );
        assert_eq!(codes(&notes), vec!["partition_key_filter"]);
    }

    #[test]
    fn literals_cannot_fake_a_filter() {
        let notes = review(
            "SELECT * FROM c WHERE c.note = 'c.tenantId = 1 ORDER BY c.a, c.b'",
            &default_facts(),
            None,
        );
        assert_eq!(codes(&notes), vec!["cross_partition"]);
    }

    #[test]
    fn flags_filters_on_excluded_paths_once() {
        let notes = review(
            "SELECT * FROM c WHERE c.tenantId = 't' AND c.payload.kind = 'a' AND c.payload.kind != 'b'",
            &default_facts(),
            None,
        );
        assert_eq!(
            codes(&notes),
            vec!["partition_key_filter", "unindexed_filter"]
        );
        assert!(notes[1].message.contains("c.payload.kind"));
    }

    #[test]
    fn multi_field_order_by_needs_a_composite_index() {
        let query =
            "SELECT * FROM c WHERE c.tenantId = 't' ORDER BY c.status ASC, c.createdAt DESC";
        assert!(codes(&review(query, &default_facts(), None)).contains(&"missing_composite_index"));

        let with_index = facts(json!({
            "compositeIndexes": [[
                {"path": "/status", "order": "ascending"},
                {"path": "/createdAt", "order": "descending"}
            ]]
        }));
        assert!(!codes(&review(query, &with_index, None)).contains(&"missing_composite_index"));
    }

    #[test]
    fn order_by_on_an_excluded_path_is_flagged() {
        let notes = review(
            "SELECT * FROM c WHERE c.tenantId = 't' ORDER BY c.payload.at DESC",
            &default_facts(),
            None,
        );
        assert!(codes(&notes).contains(&"unindexed_order_by"));
    }

    #[test]
    fn functions_on_filtered_properties_are_flagged() {
        let notes = review(
            "SELECT * FROM c WHERE c.tenantId = 't' AND LOWER(c.name) = 'bob'",
            &default_facts(),
            None,
        );
        assert!(codes(&notes).contains(&"function_on_filter"));

        let notes = review(
            "SELECT * FROM c WHERE c.tenantId = 't' AND CONTAINS(c.name, 'bo')",
            &default_facts(),
            None,
        );
        assert!(codes(&notes).contains(&"substring_scan"));
    }

    #[test]
    fn unbounded_select_star_is_mentioned() {
        assert!(
            codes(&review("SELECT * FROM c", &default_facts(), None)).contains(&"unbounded_read")
        );
        assert!(
            !codes(&review("SELECT TOP 10 * FROM c", &default_facts(), None))
                .contains(&"unbounded_read")
        );
    }

    #[test]
    fn disabled_indexing_is_reported() {
        let notes = review(
            "SELECT * FROM c WHERE c.tenantId = 't'",
            &facts(json!({"indexingMode": "none"})),
            None,
        );
        assert_eq!(notes[0].code, "indexing_disabled");
    }

    #[test]
    fn finds_accessors_including_bracketed_ones() {
        assert_eq!(
            accessors("c.a = 1 AND c[\"first-name\"] = 'x' AND abc.d = 2 AND c.items[0].sku = 'y'"),
            vec!["c.a", "c[\"first-name\"]", "c.items[0].sku"]
        );
    }

    #[test]
    fn masks_escaped_quotes_inside_literals() {
        assert_eq!(
            mask_string_literals("c.a = 'it\\'s' AND"),
            "c.a = '_____' AND"
        );
    }
}
