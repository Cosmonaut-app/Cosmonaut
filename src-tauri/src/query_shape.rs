//! Recognises the query shapes that cannot be fanned out by the gateway, and
//! merges their per-partition results.
//!
//! Cosmos DB executes a query against one physical partition at a time. Anything
//! that has to see the whole container at once — an aggregate, a GROUP BY, a
//! DISTINCT, an ORDER BY — needs a client that can combine partial results. The
//! Rust SDK advertises no such support (`SUPPORTED_QUERY_FEATURES = "None"`), so
//! the gateway rejects those queries cross-partition with a bare `400`.
//!
//! This module is deliberately not a SQL engine. It recognises the handful of
//! shapes the app itself generates and merges those; anything else is reported as
//! unsupported rather than silently returning a wrong answer, which for an
//! aggregate would be indistinguishable from a right one.

use std::collections::HashMap;

/// The aggregate functions whose partial results can be combined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggregateKind {
    /// Partial counts add up.
    Count,
    /// Partial sums add up.
    Sum,
    Min,
    Max,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

/// What a query needs from the client in order to run across partitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryShape {
    /// Projection and filtering only — the gateway fans this out itself.
    Simple,
    /// `SELECT VALUE <AGG>(...)`, returning a single scalar.
    ValueAggregate(AggregateKind),
    /// `SELECT <field> AS <alias>, COUNT(1) AS <alias> ... GROUP BY <field>`.
    GroupByCount {
        key_alias: String,
        count_alias: String,
    },
    /// `SELECT DISTINCT VALUE <field>`.
    DistinctValue,
    /// `ORDER BY <field> ASC|DESC`, optionally with `TOP n`.
    OrderBy {
        field: String,
        direction: SortDirection,
        top: Option<usize>,
    },
    /// Recognised as needing client-side work, but not in a way this module can
    /// perform correctly.
    Unsupported(&'static str),
}

/// Strips string literals so keywords inside them cannot be mistaken for syntax.
fn without_string_literals(query: &str) -> String {
    let mut result = String::with_capacity(query.len());
    let mut in_string = false;
    for ch in query.chars() {
        match ch {
            '\'' => in_string = !in_string,
            _ if in_string => result.push(' '),
            _ => result.push(ch),
        }
    }
    result
}

fn normalize(query: &str) -> String {
    without_string_literals(query)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn contains_keyword(normalized_upper: &str, keyword: &str) -> bool {
    let padded = format!(" {} ", normalized_upper);
    padded.contains(&format!(" {} ", keyword))
}

fn capture_between<'a>(haystack: &'a str, start: &str, end: Option<&str>) -> Option<&'a str> {
    let from = haystack.find(start)? + start.len();
    let rest = &haystack[from..];
    let to = end
        .and_then(|marker| rest.find(marker))
        .unwrap_or(rest.len());
    Some(rest[..to].trim())
}

fn aggregate_kind(name: &str) -> Option<AggregateKind> {
    match name {
        "COUNT" => Some(AggregateKind::Count),
        "SUM" => Some(AggregateKind::Sum),
        "MIN" => Some(AggregateKind::Min),
        "MAX" => Some(AggregateKind::Max),
        _ => None,
    }
}

/// Reads an alias out of `<expression> AS <alias>`, defaulting when absent.
fn alias_of(projection: &str, default: &str) -> String {
    let upper = projection.to_uppercase();
    match upper.rfind(" AS ") {
        Some(index) => projection[index + 4..].trim().to_string(),
        None => default.to_string(),
    }
}

/// Classifies a query by what merging it would need.
pub fn classify(query: &str) -> QueryShape {
    let normalized = normalize(query);
    let upper = normalized.to_uppercase();

    // OFFSET/LIMIT has to be applied after every partition is combined, and the
    // gateway will not do it, so there is nothing to fall back to.
    if contains_keyword(&upper, "OFFSET") {
        return QueryShape::Unsupported("OFFSET/LIMIT");
    }

    let has_group_by = upper.contains(" GROUP BY ");
    let has_order_by = upper.contains(" ORDER BY ");
    let has_aggregate = ["COUNT(", "SUM(", "AVG(", "MIN(", "MAX("]
        .iter()
        .any(|func| upper.contains(func));
    let has_distinct = upper.contains("SELECT DISTINCT ");
    let needs_merging = has_group_by || has_order_by || has_aggregate || has_distinct;

    // A JOIN within a document is per-document work the gateway fans out
    // happily. Combined with merging, the merge would have to understand the
    // flattened shape, which this module does not.
    if contains_keyword(&upper, "JOIN") {
        return if needs_merging {
            QueryShape::Unsupported("a JOIN combined with aggregation or ordering")
        } else {
            QueryShape::Simple
        };
    }

    if has_group_by && has_order_by {
        return QueryShape::Unsupported("GROUP BY combined with ORDER BY");
    }

    if has_group_by {
        return classify_group_by(&normalized, &upper);
    }

    if has_aggregate {
        return classify_aggregate(&normalized, &upper);
    }

    if upper.contains("SELECT DISTINCT VALUE ") {
        return QueryShape::DistinctValue;
    }
    if upper.contains("SELECT DISTINCT ") {
        // Deduplicating whole documents needs a canonical form for each; the
        // VALUE form covers what the app generates.
        return QueryShape::Unsupported("SELECT DISTINCT without VALUE");
    }

    if has_order_by {
        return classify_order_by(&normalized, &upper);
    }

    QueryShape::Simple
}

fn classify_group_by(normalized: &str, upper: &str) -> QueryShape {
    let projections = match capture_between(normalized, "SELECT ", Some(" FROM ")) {
        Some(projections) => projections,
        None => return QueryShape::Unsupported("GROUP BY without a projection"),
    };
    let parts: Vec<&str> = projections.split(',').map(str::trim).collect();
    if parts.len() != 2 {
        return QueryShape::Unsupported("GROUP BY with more than one aggregate");
    }

    let counts_rows = parts[1].to_uppercase().contains("COUNT(");
    if !counts_rows {
        return QueryShape::Unsupported("GROUP BY with a non-count aggregate");
    }
    if upper.contains("AVG(") {
        return QueryShape::Unsupported("AVG across partitions");
    }

    QueryShape::GroupByCount {
        key_alias: alias_of(parts[0], "value"),
        count_alias: alias_of(parts[1], "count"),
    }
}

fn classify_aggregate(normalized: &str, upper: &str) -> QueryShape {
    if upper.contains("AVG(") {
        // An average cannot be recombined from per-partition averages without
        // their counts, which the query does not return.
        return QueryShape::Unsupported("AVG across partitions");
    }

    let Some(projection) = capture_between(upper, "SELECT VALUE ", Some(" FROM ")) else {
        // Cosmos DB itself only fans out aggregates in the `VALUE` form.
        return QueryShape::Unsupported("aggregate without SELECT VALUE");
    };

    let Some(open) = projection.find('(') else {
        return QueryShape::Unsupported("aggregate projection");
    };
    let function = projection[..open].trim();
    let Some(kind) = aggregate_kind(function) else {
        return QueryShape::Unsupported("aggregate function");
    };

    // "SELECT VALUE COUNT(1)" is one aggregate; "SELECT VALUE {a: MIN(..), ...}"
    // is several packed into an object, which would need field-wise merging.
    if projection.trim_start().starts_with('{') || projection.matches('(').count() > 1 {
        return QueryShape::Unsupported("multiple aggregates in one projection");
    }
    let _ = normalized;

    QueryShape::ValueAggregate(kind)
}

fn classify_order_by(normalized: &str, upper: &str) -> QueryShape {
    // The caller only reaches here when the clause is present, and a clause with
    // nothing after it cannot survive normalization, so both lookups below are
    // total rather than fallible.
    let clause = capture_between(upper, " ORDER BY ", None).unwrap_or_default();
    if clause.contains(',') {
        return QueryShape::Unsupported("ORDER BY on more than one field");
    }

    let mut parts = clause.split_whitespace().skip(1);
    let direction = match parts.next() {
        Some("DESC") => SortDirection::Descending,
        None | Some("ASC") => SortDirection::Ascending,
        Some(_) => return QueryShape::Unsupported("ORDER BY direction"),
    };

    // Take the field from the original text so its case survives; the uppercase
    // copy is only used for locating the clause.
    let field = capture_between(normalized, " ORDER BY ", None)
        .and_then(|clause| clause.split_whitespace().next())
        .unwrap_or_default()
        .to_string();

    let top = capture_between(upper, "SELECT TOP ", Some(" "))
        .and_then(|value| value.parse::<usize>().ok());

    QueryShape::OrderBy {
        field,
        direction,
        top,
    }
}

impl QueryShape {
    /// Whether the gateway can serve this shape across partitions on its own.
    pub fn servable_by_gateway(&self) -> bool {
        matches!(self, QueryShape::Simple)
    }
}

fn as_f64(value: &serde_json::Value) -> Option<f64> {
    value.as_f64()
}

/// Reads a dotted path ("a.b") out of a document, for ORDER BY comparisons.
fn field_value<'a>(document: &'a serde_json::Value, field: &str) -> Option<&'a serde_json::Value> {
    let path = field.strip_prefix("c.").unwrap_or(field);
    let mut current = document;
    for segment in path.split('.') {
        current = current.get(segment)?;
    }
    Some(current)
}

/// Orders two JSON values the way Cosmos DB does for a sort key.
fn compare_values(
    a: Option<&serde_json::Value>,
    b: Option<&serde_json::Value>,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        // A document missing the sort field sorts last, rather than being
        // dropped or treated as zero.
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
            _ => match (a.as_str(), b.as_str()) {
                (Some(a), Some(b)) => a.cmp(b),
                _ => Ordering::Equal,
            },
        },
    }
}

/// Combines the per-partition results of a query into the answer the caller
/// would have got had one partition held everything.
pub fn merge(shape: &QueryShape, pages: Vec<Vec<serde_json::Value>>) -> Vec<serde_json::Value> {
    match shape {
        QueryShape::ValueAggregate(kind) => merge_value_aggregate(*kind, pages),
        QueryShape::GroupByCount {
            key_alias,
            count_alias,
        } => merge_group_by_count(key_alias, count_alias, pages),
        QueryShape::DistinctValue => merge_distinct(pages),
        QueryShape::OrderBy {
            field,
            direction,
            top,
        } => merge_order_by(field, *direction, *top, pages),
        // Nothing to combine: the caller concatenates the partitions itself.
        QueryShape::Simple | QueryShape::Unsupported(_) => pages.into_iter().flatten().collect(),
    }
}

fn merge_value_aggregate(
    kind: AggregateKind,
    pages: Vec<Vec<serde_json::Value>>,
) -> Vec<serde_json::Value> {
    let values: Vec<f64> = pages
        .into_iter()
        .flatten()
        .filter_map(|value| as_f64(&value))
        .collect();

    // A container with no documents at all still answers COUNT with 0, while
    // MIN/MAX of nothing is undefined and comes back as an empty result.
    if values.is_empty() {
        return match kind {
            AggregateKind::Count | AggregateKind::Sum => vec![serde_json::json!(0)],
            AggregateKind::Min | AggregateKind::Max => Vec::new(),
        };
    }

    let merged = match kind {
        AggregateKind::Count | AggregateKind::Sum => values.iter().sum::<f64>(),
        AggregateKind::Min => values.iter().copied().fold(f64::INFINITY, f64::min),
        AggregateKind::Max => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    };

    vec![json_number(merged)]
}

/// Renders a merged aggregate, keeping whole numbers integral.
fn json_number(value: f64) -> serde_json::Value {
    if value.fract() == 0.0 && value.abs() < 9.007_199_254_740_992e15 {
        serde_json::json!(value as i64)
    } else {
        serde_json::json!(value)
    }
}

fn merge_group_by_count(
    key_alias: &str,
    count_alias: &str,
    pages: Vec<Vec<serde_json::Value>>,
) -> Vec<serde_json::Value> {
    let mut totals: HashMap<String, (serde_json::Value, f64)> = HashMap::new();
    let mut order: Vec<String> = Vec::new();

    for row in pages.into_iter().flatten() {
        let key = row
            .get(key_alias)
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        // The key is grouped by its serialized form so that values of different
        // types ("1" and 1) stay distinct, as they are in Cosmos DB.
        let key_id = key.to_string();
        let count = row.get(count_alias).and_then(as_f64).unwrap_or(0.0);

        match totals.get_mut(&key_id) {
            Some((_, total)) => *total += count,
            None => {
                order.push(key_id.clone());
                totals.insert(key_id, (key, count));
            }
        }
    }

    order
        .into_iter()
        .filter_map(|key_id| totals.remove(&key_id))
        .map(|(key, total)| {
            serde_json::json!({
                key_alias: key,
                count_alias: json_number(total),
            })
        })
        .collect()
}

fn merge_distinct(pages: Vec<Vec<serde_json::Value>>) -> Vec<serde_json::Value> {
    let mut seen: Vec<String> = Vec::new();
    let mut result = Vec::new();
    for value in pages.into_iter().flatten() {
        let id = value.to_string();
        if !seen.contains(&id) {
            seen.push(id);
            result.push(value);
        }
    }
    result
}

fn merge_order_by(
    field: &str,
    direction: SortDirection,
    top: Option<usize>,
    pages: Vec<Vec<serde_json::Value>>,
) -> Vec<serde_json::Value> {
    let mut all: Vec<serde_json::Value> = pages.into_iter().flatten().collect();
    all.sort_by(|a, b| {
        let ordering = compare_values(field_value(a, field), field_value(b, field));
        match direction {
            SortDirection::Ascending => ordering,
            SortDirection::Descending => ordering.reverse(),
        }
    });

    // Each partition already applied the TOP, so it has to be applied again to
    // the merged list or the result is `top × partitions` rows.
    if let Some(limit) = top {
        all.truncate(limit);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_projections_and_filters_are_left_to_the_gateway() {
        assert_eq!(classify("SELECT * FROM c"), QueryShape::Simple);
        assert_eq!(
            classify("SELECT c.id, c._ts FROM c WHERE c.status = 'open'"),
            QueryShape::Simple
        );
        assert!(classify("SELECT * FROM c").servable_by_gateway());
    }

    #[test]
    fn value_aggregates_are_recognised_by_function() {
        assert_eq!(
            classify("SELECT VALUE COUNT(1) FROM c"),
            QueryShape::ValueAggregate(AggregateKind::Count)
        );
        assert_eq!(
            classify("SELECT VALUE SUM(c.total) FROM c"),
            QueryShape::ValueAggregate(AggregateKind::Sum)
        );
        assert_eq!(
            classify("select value min(c.total) from c"),
            QueryShape::ValueAggregate(AggregateKind::Min)
        );
        assert_eq!(
            classify("SELECT VALUE MAX(c.total) FROM c WHERE c._ts >= 1"),
            QueryShape::ValueAggregate(AggregateKind::Max)
        );
        assert!(!classify("SELECT VALUE COUNT(1) FROM c").servable_by_gateway());
    }

    #[test]
    fn aggregates_that_cannot_be_recombined_are_rejected() {
        // An average of averages is not the average; the per-partition counts
        // needed to weight them are not in the result.
        assert!(matches!(
            classify("SELECT VALUE AVG(c.total) FROM c"),
            QueryShape::Unsupported(_)
        ));
        assert!(matches!(
            classify("SELECT COUNT(1) AS total FROM c"),
            QueryShape::Unsupported(_)
        ));
        assert!(matches!(
            classify(r#"SELECT VALUE { "min": MIN(c.a), "max": MAX(c.a) } FROM c"#),
            QueryShape::Unsupported(_)
        ));
    }

    #[test]
    fn group_by_count_captures_its_aliases() {
        assert_eq!(
            classify("SELECT c.status AS value, COUNT(1) AS count FROM c GROUP BY c.status"),
            QueryShape::GroupByCount {
                key_alias: "value".to_string(),
                count_alias: "count".to_string(),
            }
        );
        assert_eq!(
            classify("SELECT c.pk AS partitionKey, COUNT(1) AS total FROM c GROUP BY c.pk"),
            QueryShape::GroupByCount {
                key_alias: "partitionKey".to_string(),
                count_alias: "total".to_string(),
            }
        );
    }

    #[test]
    fn group_by_shapes_beyond_counting_are_rejected() {
        assert!(matches!(
            classify("SELECT c.a AS value, SUM(c.b) AS total FROM c GROUP BY c.a"),
            QueryShape::Unsupported(_)
        ));
        assert!(matches!(
            classify("SELECT c.a, COUNT(1) AS n, SUM(c.b) AS s FROM c GROUP BY c.a"),
            QueryShape::Unsupported(_)
        ));
        assert!(matches!(
            classify("SELECT c.a AS value, COUNT(1) AS count FROM c GROUP BY c.a ORDER BY c.a"),
            QueryShape::Unsupported(_)
        ));
    }

    #[test]
    fn distinct_is_supported_only_in_the_value_form() {
        assert_eq!(
            classify("SELECT DISTINCT VALUE c.status FROM c"),
            QueryShape::DistinctValue
        );
        assert!(matches!(
            classify("SELECT DISTINCT c.status FROM c"),
            QueryShape::Unsupported(_)
        ));
    }

    #[test]
    fn order_by_captures_field_direction_and_top() {
        assert_eq!(
            classify("SELECT TOP 100 * FROM c ORDER BY c._ts DESC"),
            QueryShape::OrderBy {
                field: "c._ts".to_string(),
                direction: SortDirection::Descending,
                top: Some(100),
            }
        );
        assert_eq!(
            classify("SELECT * FROM c ORDER BY c.name"),
            QueryShape::OrderBy {
                field: "c.name".to_string(),
                direction: SortDirection::Ascending,
                top: None,
            }
        );
    }

    #[test]
    fn multi_field_ordering_and_joins_are_rejected() {
        assert!(matches!(
            classify("SELECT * FROM c ORDER BY c.a, c.b"),
            QueryShape::Unsupported(_)
        ));
        // A JOIN inside a document is per-document work, so on its own it is
        // fanned out by the gateway like any other projection.
        assert_eq!(
            classify("SELECT * FROM c JOIN t IN c.tags"),
            QueryShape::Simple
        );
        assert!(matches!(
            classify("SELECT VALUE COUNT(1) FROM c JOIN t IN c.tags"),
            QueryShape::Unsupported(_)
        ));
        assert!(matches!(
            classify("SELECT * FROM c OFFSET 10 LIMIT 5"),
            QueryShape::Unsupported(_)
        ));
    }

    #[test]
    fn group_by_falls_back_to_default_aliases() {
        // Cosmos DB names an unaliased projection itself; the merge has to look
        // the row up under the same default.
        assert_eq!(
            classify("SELECT c.status, COUNT(1) FROM c GROUP BY c.status"),
            QueryShape::GroupByCount {
                key_alias: "value".to_string(),
                count_alias: "count".to_string(),
            }
        );
    }

    #[test]
    fn group_by_without_a_projection_is_rejected() {
        // No projection list at all, so there is nothing to read the key and
        // count aliases out of.
        assert!(matches!(
            classify("FROM c GROUP BY c.status"),
            QueryShape::Unsupported(_)
        ));
        assert!(matches!(
            classify("SELECT c.status GROUP BY c.status"),
            QueryShape::Unsupported(_)
        ));
    }

    #[test]
    fn an_average_anywhere_in_a_group_by_is_rejected() {
        assert!(matches!(
            classify("SELECT AVG(c.total) AS avg, COUNT(1) AS count FROM c GROUP BY c.status"),
            QueryShape::Unsupported(_)
        ));
    }

    #[test]
    fn an_aggregate_outside_the_projection_is_rejected() {
        // The aggregate is in the filter, so the projection has no call to read
        // a function name out of.
        assert!(matches!(
            classify("SELECT VALUE c.total FROM c WHERE c.x = COUNT(1)"),
            QueryShape::Unsupported(_)
        ));
    }

    #[test]
    fn two_aggregates_in_one_projection_are_rejected() {
        assert!(matches!(
            classify("SELECT VALUE COUNT(1) + SUM(c.total) FROM c"),
            QueryShape::Unsupported(_)
        ));
    }

    #[test]
    fn an_unrecognised_ordering_direction_is_rejected() {
        assert!(matches!(
            classify("SELECT * FROM c ORDER BY c.a SIDEWAYS"),
            QueryShape::Unsupported(_)
        ));
    }

    #[test]
    fn documents_that_all_lack_the_sort_field_keep_their_order() {
        let shape = QueryShape::OrderBy {
            field: "c.missing".to_string(),
            direction: SortDirection::Ascending,
            top: None,
        };
        let merged = merge(
            &shape,
            vec![vec![json!({ "id": "1" }), json!({ "id": "2" })]],
        );

        assert_eq!(merged[0]["id"], json!("1"));
        assert_eq!(merged[1]["id"], json!("2"));
    }

    #[test]
    fn a_missing_sort_field_sorts_last_whichever_side_it_is_on() {
        let shape = QueryShape::OrderBy {
            field: "c.name".to_string(),
            direction: SortDirection::Ascending,
            top: None,
        };

        for pages in [
            vec![vec![
                json!({ "id": "1" }),
                json!({ "id": "2", "name": "ada" }),
            ]],
            vec![vec![
                json!({ "id": "2", "name": "ada" }),
                json!({ "id": "1" }),
            ]],
        ] {
            let merged = merge(&shape, pages);
            assert_eq!(merged[0]["id"], json!("2"));
            assert_eq!(merged[1]["id"], json!("1"));
        }
    }

    #[test]
    fn sort_values_of_incomparable_types_are_left_alone() {
        // Booleans and objects have no ordering here; the rows stay as they came
        // rather than being dropped.
        let shape = QueryShape::OrderBy {
            field: "c.flag".to_string(),
            direction: SortDirection::Descending,
            top: None,
        };
        let merged = merge(
            &shape,
            vec![vec![
                json!({ "id": "1", "flag": true }),
                json!({ "id": "2", "flag": false }),
            ]],
        );

        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn keywords_inside_string_literals_are_not_syntax() {
        // A document whose value happens to read "GROUP BY" must not turn a
        // plain filter into an unsupported shape.
        assert_eq!(
            classify("SELECT * FROM c WHERE c.note = 'GROUP BY order by join'"),
            QueryShape::Simple
        );
    }

    #[test]
    fn counts_and_sums_add_up_across_partitions() {
        let merged = merge(
            &QueryShape::ValueAggregate(AggregateKind::Count),
            vec![vec![json!(4)], vec![json!(6)], vec![]],
        );
        assert_eq!(merged, vec![json!(10)]);
    }

    #[test]
    fn an_empty_container_still_counts_zero() {
        assert_eq!(
            merge(
                &QueryShape::ValueAggregate(AggregateKind::Count),
                vec![vec![], vec![]]
            ),
            vec![json!(0)]
        );
        // MIN of nothing has no value to report, so the result stays empty
        // rather than claiming zero.
        assert!(merge(
            &QueryShape::ValueAggregate(AggregateKind::Min),
            vec![vec![], vec![]]
        )
        .is_empty());
    }

    #[test]
    fn min_and_max_take_the_extremes() {
        assert_eq!(
            merge(
                &QueryShape::ValueAggregate(AggregateKind::Min),
                vec![vec![json!(7)], vec![json!(3)], vec![json!(9)]]
            ),
            vec![json!(3)]
        );
        assert_eq!(
            merge(
                &QueryShape::ValueAggregate(AggregateKind::Max),
                vec![vec![json!(7)], vec![json!(3)], vec![json!(9)]]
            ),
            vec![json!(9)]
        );
    }

    #[test]
    fn fractional_sums_keep_their_precision() {
        let merged = merge(
            &QueryShape::ValueAggregate(AggregateKind::Sum),
            vec![vec![json!(1.5)], vec![json!(2.25)]],
        );
        assert_eq!(merged, vec![json!(3.75)]);
    }

    #[test]
    fn group_counts_are_added_per_key() {
        let shape = QueryShape::GroupByCount {
            key_alias: "value".to_string(),
            count_alias: "count".to_string(),
        };
        let merged = merge(
            &shape,
            vec![
                vec![
                    json!({ "value": "open", "count": 2 }),
                    json!({ "value": "done", "count": 1 }),
                ],
                vec![json!({ "value": "open", "count": 3 })],
            ],
        );

        assert_eq!(
            merged,
            vec![
                json!({ "value": "open", "count": 5 }),
                json!({ "value": "done", "count": 1 }),
            ]
        );
    }

    #[test]
    fn group_keys_of_different_types_stay_separate() {
        let shape = QueryShape::GroupByCount {
            key_alias: "value".to_string(),
            count_alias: "count".to_string(),
        };
        let merged = merge(
            &shape,
            vec![vec![
                json!({ "value": 1, "count": 1 }),
                json!({ "value": "1", "count": 1 }),
            ]],
        );

        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn distinct_values_are_deduplicated_across_partitions() {
        let merged = merge(
            &QueryShape::DistinctValue,
            vec![vec![json!("a"), json!("b")], vec![json!("b"), json!("c")]],
        );

        assert_eq!(merged, vec![json!("a"), json!("b"), json!("c")]);
    }

    #[test]
    fn ordering_merges_partitions_and_reapplies_top() {
        let shape = QueryShape::OrderBy {
            field: "c._ts".to_string(),
            direction: SortDirection::Descending,
            top: Some(3),
        };
        let merged = merge(
            &shape,
            vec![
                vec![
                    json!({ "id": "a", "_ts": 10 }),
                    json!({ "id": "b", "_ts": 4 }),
                ],
                vec![
                    json!({ "id": "c", "_ts": 8 }),
                    json!({ "id": "d", "_ts": 6 }),
                ],
            ],
        );

        // Each partition already applied TOP 3, so without re-applying it the
        // caller would get six rows back.
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0]["id"], json!("a"));
        assert_eq!(merged[1]["id"], json!("c"));
        assert_eq!(merged[2]["id"], json!("d"));
    }

    #[test]
    fn ordering_ascends_by_string_and_puts_missing_fields_last() {
        let shape = QueryShape::OrderBy {
            field: "c.name".to_string(),
            direction: SortDirection::Ascending,
            top: None,
        };
        let merged = merge(
            &shape,
            vec![vec![
                json!({ "id": "1" }),
                json!({ "id": "2", "name": "zoe" }),
                json!({ "id": "3", "name": "ada" }),
            ]],
        );

        assert_eq!(merged[0]["id"], json!("3"));
        assert_eq!(merged[1]["id"], json!("2"));
        assert_eq!(merged[2]["id"], json!("1"));
    }

    #[test]
    fn ordering_reads_nested_fields() {
        let shape = QueryShape::OrderBy {
            field: "c.address.zip".to_string(),
            direction: SortDirection::Ascending,
            top: None,
        };
        let merged = merge(
            &shape,
            vec![vec![
                json!({ "id": "1", "address": { "zip": 9 } }),
                json!({ "id": "2", "address": { "zip": 2 } }),
            ]],
        );

        assert_eq!(merged[0]["id"], json!("2"));
    }

    #[test]
    fn simple_and_unsupported_shapes_concatenate() {
        let pages = vec![vec![json!({ "id": "a" })], vec![json!({ "id": "b" })]];
        assert_eq!(merge(&QueryShape::Simple, pages.clone()).len(), 2);
        assert_eq!(merge(&QueryShape::Unsupported("JOIN"), pages).len(), 2);
    }
}
