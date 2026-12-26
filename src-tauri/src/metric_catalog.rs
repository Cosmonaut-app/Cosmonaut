//! What Azure Monitor actually publishes for an account.
//!
//! Metric names and their aggregations are not uniform: Cosmos DB's
//! `TotalRequests` supports no maximum, `TotalRequestsPreview` exists on some
//! accounts and not others, and `ServerSideLatencyDirect` depends on how the
//! account is reached. Asking for an aggregation a metric does not have is not
//! a partial result — it is
//!
//! ```text
//! 501 InvalidSamplingType: Sampling type is not found. SamplingType:Max.
//! ```
//!
//! which takes the whole request with it, including the metrics that would have
//! worked. That is what left the request charts reading zero.
//!
//! So requests are built from the account's own metric definitions rather than
//! from a hardcoded guess.

use std::collections::HashMap;

use serde_json::Value;

/// One metric as the account describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricDefinition {
    /// The name as Azure spells it, which is what a request must use.
    pub name: String,
    pub supported_aggregations: Vec<String>,
    pub primary_aggregation: Option<String>,
}

impl MetricDefinition {
    fn supports(&self, aggregation: &str) -> bool {
        self.supported_aggregations
            .iter()
            .any(|supported| supported.eq_ignore_ascii_case(aggregation))
    }
}

/// Metrics that can be asked for in one request, and the aggregation list to
/// ask them for. An empty list means the request omits `aggregation` and takes
/// each metric's primary.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricRequestGroup {
    pub metrics: Vec<String>,
    pub aggregations: Vec<String>,
}

/// The metrics an account publishes, keyed case-insensitively.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MetricCatalog {
    entries: HashMap<String, MetricDefinition>,
}

/// Aggregations worth asking for, in the order a caller usually wants them.
/// `None` is a real Azure value and never useful here.
pub const USEFUL_AGGREGATIONS: [&str; 4] = ["Total", "Average", "Maximum", "Count"];

fn key(metric: &str) -> String {
    metric.to_ascii_lowercase()
}

impl MetricCatalog {
    /// Reads a `metricDefinitions` response.
    pub fn from_response(response: &Value) -> Self {
        let mut entries = HashMap::new();

        for definition in response["value"].as_array().into_iter().flatten() {
            let Some(name) = definition["name"]["value"].as_str() else {
                continue;
            };
            let supported_aggregations: Vec<String> = definition["supportedAggregationTypes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| value.as_str())
                .filter(|value| !value.eq_ignore_ascii_case("None"))
                .map(|value| value.to_string())
                .collect();

            entries.insert(
                key(name),
                MetricDefinition {
                    name: name.to_string(),
                    supported_aggregations,
                    primary_aggregation: definition["primaryAggregationType"]
                        .as_str()
                        .map(|value| value.to_string()),
                },
            );
        }

        Self { entries }
    }

    /// Whether anything was read. An empty catalog means the definitions call
    /// failed, and callers fall back to asking for what they always asked for
    /// rather than filtering every metric away.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, metric: &str) -> Option<&MetricDefinition> {
        self.entries.get(&key(metric))
    }

    /// Keeps the metrics the account publishes, spelled the way it spells them.
    ///
    /// An unknown metric is dropped rather than requested: Azure answers a
    /// request naming one with an error for the whole request.
    pub fn known_metrics<'a>(&self, wanted: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        if self.is_empty() {
            return wanted
                .into_iter()
                .map(|metric| metric.to_string())
                .collect();
        }
        wanted
            .into_iter()
            .filter_map(|metric| self.get(metric).map(|found| found.name.clone()))
            .collect()
    }

    /// The aggregations to ask for when requesting `metric` on its own.
    ///
    /// Empty means "ask for nothing": Azure Monitor treats a missing
    /// `aggregation` as "give me the primary one", which is always right and
    /// never a 501. That is the honest answer for a metric the catalog does not
    /// know.
    pub fn aggregations_for_metric(&self, metric: &str, wanted: &[&str]) -> Vec<String> {
        let Some(definition) = self.get(metric) else {
            return Vec::new();
        };

        let supported: Vec<String> = wanted
            .iter()
            .filter(|aggregation| definition.supports(aggregation))
            .map(|aggregation| aggregation.to_string())
            .collect();

        if !supported.is_empty() {
            return supported;
        }
        definition.primary_aggregation.clone().into_iter().collect()
    }

    /// Splits metrics into requests whose aggregation list every member of that
    /// request supports.
    ///
    /// One request carries one aggregation list for all of its metrics, and an
    /// aggregation one of them does not have fails the request outright. The
    /// intersection across a mixed set is routinely empty —
    /// `NormalizedRUConsumption` has no total, `TotalRequests` has no maximum —
    /// so the metrics are grouped by what they can be asked for together rather
    /// than forced into one call.
    ///
    /// An unknown catalog yields a single group with no aggregation, which asks
    /// Azure for each metric's primary.
    pub fn group_for_request<'a>(
        &self,
        metrics: impl IntoIterator<Item = &'a str>,
        wanted: &[&str],
    ) -> Vec<MetricRequestGroup> {
        let names = self.known_metrics(metrics);
        if names.is_empty() {
            return Vec::new();
        }
        if self.is_empty() {
            return vec![MetricRequestGroup {
                metrics: names,
                aggregations: Vec::new(),
            }];
        }

        let mut groups: Vec<MetricRequestGroup> = Vec::new();
        for name in names {
            let aggregations = self.aggregations_for_metric(&name, wanted);
            match groups
                .iter_mut()
                .find(|group| group.aggregations == aggregations)
            {
                Some(group) => group.metrics.push(name),
                None => groups.push(MetricRequestGroup {
                    metrics: vec![name],
                    aggregations,
                }),
            }
        }
        groups
    }
}

/// Per-metric failures Azure reports inside an otherwise successful response.
///
/// A metric that could not be sampled comes back with empty `timeseries` and an
/// `errorMessage`, and the HTTP status stays 200. Read as data that is a chart
/// of zero, which is indistinguishable from an idle account.
pub fn response_errors(response: &Value) -> Vec<String> {
    response["value"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|metric| {
            let message = metric["errorMessage"].as_str()?;
            let name = metric["name"]["value"]
                .as_str()
                .or_else(|| metric["name"]["localizedValue"].as_str())
                .unwrap_or("A metric");
            Some(format!("{name}: {message}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> MetricCatalog {
        MetricCatalog::from_response(&json!({
            "value": [
                {
                    "name": { "value": "TotalRequests" },
                    "primaryAggregationType": "Count",
                    "supportedAggregationTypes": ["None", "Count", "Total"]
                },
                {
                    "name": { "value": "NormalizedRUConsumption" },
                    "primaryAggregationType": "Maximum",
                    "supportedAggregationTypes": ["None", "Maximum", "Average"]
                },
                {
                    "name": { "value": "DataUsage" },
                    "primaryAggregationType": "Total",
                    "supportedAggregationTypes": ["None", "Total", "Average", "Maximum"]
                },
                {
                    "name": { "value": "IndexUsage" },
                    "primaryAggregationType": "Total",
                    "supportedAggregationTypes": ["None", "Total", "Average", "Maximum"]
                }
            ]
        }))
    }

    #[test]
    fn definitions_are_read_case_insensitively() {
        let catalog = catalog();

        assert_eq!(
            catalog.get("totalrequests").map(|d| d.name.as_str()),
            Some("TotalRequests")
        );
        assert!(catalog.get("ServerSideLatencyDirect").is_none());
    }

    #[test]
    fn the_none_aggregation_is_not_offered() {
        // Azure lists it; asking for it returns nothing useful.
        let catalog = catalog();
        let supported = &catalog.get("TotalRequests").unwrap().supported_aggregations;

        assert_eq!(supported, &["Count".to_string(), "Total".to_string()]);
    }

    #[test]
    fn an_unsupported_aggregation_is_never_requested() {
        // This is the 501: TotalRequests has no maximum, and asking for one
        // fails the whole request rather than that one metric.
        let aggregations = catalog().aggregations_for_metric("TotalRequests", &USEFUL_AGGREGATIONS);

        assert_eq!(aggregations, vec!["Total".to_string(), "Count".to_string()]);
    }

    #[test]
    fn a_metric_falls_back_to_its_primary_when_nothing_wanted_is_supported() {
        let aggregations = catalog().aggregations_for_metric("NormalizedRUConsumption", &["Total"]);

        assert_eq!(aggregations, vec!["Maximum".to_string()]);
    }

    #[test]
    fn metrics_that_cannot_share_an_aggregation_list_are_split_apart() {
        // NormalizedRUConsumption has no total and TotalRequests has no
        // maximum, so there is no list that serves both. Forcing them into one
        // request is the 501 all over again.
        let groups = catalog().group_for_request(
            ["TotalRequests", "NormalizedRUConsumption"],
            &USEFUL_AGGREGATIONS,
        );

        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].metrics, vec!["TotalRequests".to_string()]);
        assert_eq!(
            groups[0].aggregations,
            vec!["Total".to_string(), "Count".to_string()]
        );
        assert_eq!(
            groups[1].metrics,
            vec!["NormalizedRUConsumption".to_string()]
        );
        assert_eq!(
            groups[1].aggregations,
            vec!["Average".to_string(), "Maximum".to_string()]
        );
    }

    #[test]
    fn metrics_that_can_share_a_list_travel_in_one_request() {
        let groups = catalog().group_for_request(["DataUsage", "IndexUsage"], &USEFUL_AGGREGATIONS);

        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0].metrics,
            vec!["DataUsage".to_string(), "IndexUsage".to_string()]
        );
    }

    #[test]
    fn an_unknown_catalog_asks_for_no_aggregation_at_all() {
        // Azure reads a missing `aggregation` as "the primary one", which is
        // always supported. Guessing a list is what produced the 501.
        let groups = MetricCatalog::default()
            .group_for_request(["TotalRequests", "Whatever"], &USEFUL_AGGREGATIONS);

        assert_eq!(groups.len(), 1);
        assert!(groups[0].aggregations.is_empty());
        assert_eq!(
            groups[0].metrics,
            vec!["TotalRequests".to_string(), "Whatever".to_string()]
        );
    }

    #[test]
    fn a_metric_the_account_does_not_publish_is_not_grouped() {
        let groups = catalog().group_for_request(["TotalRequestsPreview"], &USEFUL_AGGREGATIONS);

        assert!(groups.is_empty());
    }

    #[test]
    fn unknown_metrics_are_dropped_rather_than_requested() {
        let metrics = catalog().known_metrics(["TotalRequests", "TotalRequestsPreview"]);

        assert_eq!(metrics, vec!["TotalRequests".to_string()]);
    }

    #[test]
    fn a_metric_is_requested_with_the_spelling_the_account_uses() {
        assert_eq!(
            catalog().known_metrics(["totalrequests"]),
            vec!["TotalRequests".to_string()]
        );
    }

    #[test]
    fn an_empty_catalog_changes_nothing() {
        // The definitions call can fail on its own; filtering every metric away
        // in that case would turn a degraded read into an empty one.
        let empty = MetricCatalog::default();

        assert_eq!(
            empty.known_metrics(["TotalRequests", "Whatever"]),
            vec!["TotalRequests".to_string(), "Whatever".to_string()]
        );
        assert!(
            empty.group_for_request(["TotalRequests"], &["Total", "Maximum"])[0]
                .aggregations
                .is_empty()
        );
    }

    #[test]
    fn per_metric_errors_are_pulled_out_of_a_successful_response() {
        // Azure answers 200 with an empty series and an error on the metric.
        let errors = response_errors(&json!({
            "value": [
                {
                    "name": { "value": "TotalRequests" },
                    "timeseries": [],
                    "errorMessage": "Sampling type is not found. SamplingType:Max.",
                    "errorCode": "InvalidSamplingType"
                },
                { "name": { "value": "DataUsage" }, "timeseries": [] }
            ]
        }));

        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("TotalRequests: Sampling type is not found"));
    }
}
