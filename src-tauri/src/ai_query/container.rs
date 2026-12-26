//! The parts of a container's definition that decide how cheap a query is:
//! its partition key and its indexing policy.

/// One composite index, as `(path, descending)` pairs in index order.
pub type CompositeIndex = Vec<(String, bool)>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContainerFacts {
    /// Partition key paths, e.g. `["/tenantId"]`; more than one is hierarchical.
    pub partition_key_paths: Vec<String>,
    pub indexing_mode: String,
    pub included_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub composite_indexes: Vec<CompositeIndex>,
}

impl ContainerFacts {
    /// Reads the facts out of a container resource as Cosmos DB returns it.
    pub fn from_container_json(container: &serde_json::Value) -> Self {
        let strings = |value: &serde_json::Value| -> Vec<String> {
            value
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().or_else(|| item["path"].as_str()))
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };

        let policy = &container["indexingPolicy"];
        let composite_indexes = policy["compositeIndexes"]
            .as_array()
            .map(|indexes| {
                indexes
                    .iter()
                    .filter_map(|index| index.as_array())
                    .map(|index| {
                        index
                            .iter()
                            .filter_map(|part| {
                                let path = part["path"].as_str()?.to_string();
                                let descending = part["order"]
                                    .as_str()
                                    .is_some_and(|order| order.eq_ignore_ascii_case("descending"));
                                Some((path, descending))
                            })
                            .collect::<CompositeIndex>()
                    })
                    .filter(|index| !index.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        Self {
            partition_key_paths: strings(&container["partitionKey"]["paths"]),
            indexing_mode: policy["indexingMode"]
                .as_str()
                .unwrap_or("consistent")
                .to_lowercase(),
            included_paths: strings(&policy["includedPaths"]),
            excluded_paths: strings(&policy["excludedPaths"]),
            composite_indexes,
        }
    }

    /// Whether the range index covers a property path such as `/address/city`.
    ///
    /// Cosmos DB lets the most specific matching path win, so an excluded
    /// `/payload/*` beats the root `/*` include, and an included
    /// `/payload/id/?` beats that exclusion in turn.
    pub fn is_indexed(&self, path: &str) -> bool {
        if self.indexing_mode == "none" {
            return false;
        }
        // An empty policy is Cosmos DB's default, which indexes everything.
        if self.included_paths.is_empty() && self.excluded_paths.is_empty() {
            return true;
        }
        let best = |patterns: &[String]| {
            patterns
                .iter()
                .filter_map(|pattern| match_specificity(pattern, path))
                .max()
        };
        match (best(&self.included_paths), best(&self.excluded_paths)) {
            (Some(included), Some(excluded)) => included > excluded,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    /// Whether a composite index serves `ORDER BY` over these `(path, descending)`
    /// pairs, either as written or fully reversed.
    pub fn has_composite_index(&self, order_by: &[(String, bool)]) -> bool {
        self.composite_indexes.iter().any(|index| {
            index.len() == order_by.len()
                && (index.iter().zip(order_by).all(|(a, b)| a == b)
                    || index
                        .iter()
                        .zip(order_by)
                        .all(|(a, b)| a.0 == b.0 && a.1 != b.1))
        })
    }

    /// The indexing policy as prompt lines.
    pub fn describe(&self) -> String {
        let pk = match self.partition_key_paths.as_slice() {
            [] => "unknown".to_string(),
            [single] => single.clone(),
            many => format!("{} (hierarchical, in this order)", many.join(", ")),
        };
        let list = |paths: &[String]| {
            if paths.is_empty() {
                "none".to_string()
            } else {
                paths.join(", ")
            }
        };
        let composites = if self.composite_indexes.is_empty() {
            "none".to_string()
        } else {
            self.composite_indexes
                .iter()
                .map(|index| {
                    let parts: Vec<String> = index
                        .iter()
                        .map(|(path, desc)| {
                            format!("{path} {}", if *desc { "DESC" } else { "ASC" })
                        })
                        .collect();
                    format!("({})", parts.join(", "))
                })
                .collect::<Vec<_>>()
                .join("; ")
        };
        format!(
            "Partition key: {pk}\nIndexing mode: {}\nIncluded index paths: {}\nExcluded index \
             paths: {}\nComposite indexes: {composites}",
            self.indexing_mode,
            list(&self.included_paths),
            list(&self.excluded_paths),
        )
    }
}

/// How specific a match an index path pattern is for `path`, or `None` when
/// it does not cover the path at all. Longer patterns are more specific.
fn match_specificity(pattern: &str, path: &str) -> Option<usize> {
    // System paths are written quoted (`/"_etag"/?`); the quotes carry no meaning here.
    let pattern = pattern.replace('"', "");
    if let Some(prefix) = pattern.strip_suffix("/*") {
        let covers = prefix.is_empty() || path == prefix || path.starts_with(&format!("{prefix}/"));
        return covers.then_some(prefix.len() + 1);
    }
    if let Some(exact) = pattern.strip_suffix("/?") {
        return (path == exact).then_some(exact.len() + 2);
    }
    (path == pattern).then_some(pattern.len() + 2)
}

/// Converts a query accessor (`c.address.city`, `c["first-name"]`) to an index
/// path (`/address/city`). Array steps (`[]` or `[0]`) are dropped, since the
/// range index applies to array elements under the same path.
pub fn accessor_to_path(accessor: &str) -> Option<String> {
    let rest = accessor.strip_prefix("c")?;
    let mut path = String::new();
    let mut chars = rest.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '.' => {
                let name: String = std::iter::from_fn(|| {
                    chars.next_if(|c| c.is_ascii_alphanumeric() || *c == '_')
                })
                .collect();
                if name.is_empty() {
                    return None;
                }
                path.push('/');
                path.push_str(&name);
            }
            '[' => {
                let inner: String = std::iter::from_fn(|| chars.next_if(|c| *c != ']')).collect();
                chars.next();
                let quoted = inner
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .or_else(|| inner.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')));
                if let Some(name) = quoted {
                    path.push('/');
                    path.push_str(name);
                }
            }
            _ => return None,
        }
    }
    (!path.is_empty()).then_some(path)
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

    #[test]
    fn reads_partition_key_and_policy() {
        let facts = facts(json!({
            "indexingMode": "Consistent",
            "includedPaths": [{"path": "/*"}],
            "excludedPaths": [{"path": "/payload/*"}, {"path": "/\"_etag\"/?"}],
            "compositeIndexes": [[
                {"path": "/status", "order": "ascending"},
                {"path": "/createdAt", "order": "descending"}
            ]]
        }));
        assert_eq!(facts.partition_key_paths, vec!["/tenantId"]);
        assert_eq!(facts.indexing_mode, "consistent");
        assert_eq!(facts.excluded_paths.len(), 2);
        assert_eq!(
            facts.composite_indexes,
            vec![vec![
                ("/status".to_string(), false),
                ("/createdAt".to_string(), true)
            ]]
        );
        let described = facts.describe();
        assert!(described.contains("Partition key: /tenantId"));
        assert!(described.contains("(/status ASC, /createdAt DESC)"));
    }

    #[test]
    fn most_specific_path_wins() {
        let facts = facts(json!({
            "includedPaths": [{"path": "/*"}, {"path": "/payload/id/?"}],
            "excludedPaths": [{"path": "/payload/*"}]
        }));
        assert!(facts.is_indexed("/status"));
        assert!(!facts.is_indexed("/payload"));
        assert!(!facts.is_indexed("/payload/body"));
        assert!(facts.is_indexed("/payload/id"));
    }

    #[test]
    fn opt_in_policies_only_index_what_they_list() {
        let facts = facts(json!({
            "includedPaths": [{"path": "/status/?"}],
            "excludedPaths": [{"path": "/*"}]
        }));
        assert!(facts.is_indexed("/status"));
        assert!(!facts.is_indexed("/total"));
    }

    #[test]
    fn nothing_is_indexed_in_none_mode() {
        let facts = facts(json!({"indexingMode": "none"}));
        assert!(!facts.is_indexed("/id"));
    }

    #[test]
    fn an_empty_policy_indexes_everything() {
        assert!(facts(json!({})).is_indexed("/anything"));
    }

    #[test]
    fn composite_index_matches_as_written_or_reversed() {
        let facts = facts(json!({
            "compositeIndexes": [[
                {"path": "/a", "order": "ascending"},
                {"path": "/b", "order": "descending"}
            ]]
        }));
        let order = |a: bool, b: bool| vec![("/a".to_string(), a), ("/b".to_string(), b)];
        assert!(facts.has_composite_index(&order(false, true)));
        assert!(facts.has_composite_index(&order(true, false)));
        assert!(!facts.has_composite_index(&order(false, false)));
    }

    #[test]
    fn converts_accessors_to_index_paths() {
        assert_eq!(
            accessor_to_path("c.address.city").as_deref(),
            Some("/address/city")
        );
        assert_eq!(
            accessor_to_path("c[\"first-name\"]").as_deref(),
            Some("/first-name")
        );
        assert_eq!(
            accessor_to_path("c.items[0].sku").as_deref(),
            Some("/items/sku")
        );
        assert_eq!(accessor_to_path("c"), None);
        assert_eq!(accessor_to_path("x.id"), None);
    }
}
