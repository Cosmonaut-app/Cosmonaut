//! The account-wide metric panels, shaped the way the Azure portal's overview
//! blade shows them.
//!
//! The Usage dialog reads one database or container at a time; this reads the
//! whole account and splits the series the way the numbers are actually used —
//! requests by status code, normalized RU by collection, throttles by
//! collection. Those splits are the entire value of the view, and they are what
//! a plain metric read does not give you.
//!
//! Shaping is a pure function over already-fetched points so the bucketing,
//! ranking and unit handling are testable; [`crate::commands`] owns the fetch.

use serde::{Deserialize, Serialize};

use crate::models::UsageMetricPoint;

/// Series kept per panel. Azure's own blade shows ten and pages the rest; past
/// that a line chart is unreadable and the legend is taller than the plot.
pub const MAX_SERIES: usize = 10;

/// Which Azure Monitor aggregation a panel reads, and therefore how points that
/// land in the same bucket combine.
///
/// This selects a field out of the response rather than deciding what to ask
/// for: the request asks for every aggregation the metric supports, because
/// naming one it does not have fails the request outright.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aggregation {
    Total,
    Average,
    Maximum,
}

impl Aggregation {
    /// Reads the number this aggregation asked for, falling back through the
    /// others: Azure Monitor fills only the aggregations a metric supports, and
    /// a missing field is not a zero.
    fn value(self, point: &UsageMetricPoint) -> Option<f64> {
        match self {
            Aggregation::Total => point.total.or(point.count).or(point.average),
            Aggregation::Average => point.average.or(point.total).or(point.maximum),
            Aggregation::Maximum => point.maximum.or(point.average).or(point.total),
        }
    }

    /// Combines two points that share a bucket — a scope split across regions,
    /// say. Summing a percentage or averaging a count would both be wrong, so
    /// this follows the aggregation rather than picking one rule.
    fn combine(self, current: f64, next: f64, seen: usize) -> f64 {
        match self {
            Aggregation::Total => current + next,
            Aggregation::Maximum => current.max(next),
            // Running mean, so a bucket with many regions is not weighted by
            // whichever arrived last.
            Aggregation::Average => current + (next - current) / (seen as f64 + 1.0),
        }
    }
}

/// How the frontend should format a panel's numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DashboardUnit {
    Count,
    Bytes,
    Percent,
    Milliseconds,
}

/// The dimension a panel's series are split by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitBy {
    /// One series per container.
    Collection,
    /// One series per HTTP status code.
    StatusCode,
    /// One series per metric in the panel.
    Metric,
}

impl SplitBy {
    /// The `$filter` clause that asks Azure Monitor to split by this dimension.
    pub fn filter_clause(self) -> Option<&'static str> {
        match self {
            SplitBy::Collection => Some("CollectionName eq '*'"),
            SplitBy::StatusCode => Some("StatusCode eq '*'"),
            SplitBy::Metric => None,
        }
    }

    /// The label for a point, or `None` when the point carries no value for
    /// this dimension and so cannot be attributed to a series.
    fn label(self, point: &UsageMetricPoint) -> Option<String> {
        let value = match self {
            SplitBy::Collection => point.container.clone(),
            SplitBy::StatusCode => point.status_code.clone(),
            SplitBy::Metric => Some(metric_label(&point.metric)),
        }?;
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }
}

/// One panel's definition. Static, because the value of this view is that it
/// asks the same questions of every account.
#[derive(Debug, Clone, Copy)]
pub struct PanelSpec {
    pub id: &'static str,
    pub title: &'static str,
    /// What the panel is for, in one line, shown under the title.
    pub subtitle: &'static str,
    pub metrics: &'static [&'static str],
    pub aggregation: Aggregation,
    pub unit: DashboardUnit,
    pub split: SplitBy,
    /// Restricts the panel to part of a dimension, e.g. only 429 responses.
    pub filter: Option<&'static str>,
    /// Coarsest bucket the metric supports. Asking for a finer one is a 400
    /// from Azure Monitor, which would drop the panel entirely.
    pub min_interval_seconds: f64,
}

/// The panels, in the order the dashboard lays them out.
pub const PANELS: &[PanelSpec] = &[
    PanelSpec {
        id: "requests",
        title: "Total Requests",
        subtitle: "By status code. 429s are throttles, 449s are retriable write conflicts.",
        metrics: &["TotalRequests"],
        aggregation: Aggregation::Total,
        unit: DashboardUnit::Count,
        split: SplitBy::StatusCode,
        filter: None,
        min_interval_seconds: 60.0,
    },
    PanelSpec {
        id: "throttled",
        title: "Throttled Requests by Collection",
        subtitle: "429s only. The collection here is the one that ran out of budget.",
        metrics: &["TotalRequests"],
        aggregation: Aggregation::Total,
        unit: DashboardUnit::Count,
        split: SplitBy::Collection,
        filter: Some("StatusCode eq '429'"),
        min_interval_seconds: 60.0,
    },
    PanelSpec {
        id: "normalized_ru",
        title: "Normalized RU Consumption (max)",
        subtitle: "Per collection, as a share of the budget of its busiest partition.",
        metrics: &["NormalizedRUConsumption"],
        aggregation: Aggregation::Maximum,
        unit: DashboardUnit::Percent,
        split: SplitBy::Collection,
        filter: None,
        min_interval_seconds: 60.0,
    },
    PanelSpec {
        id: "storage",
        title: "Data & Index Usage",
        subtitle: "Index storage is paid for on every write, not only in storage.",
        metrics: &["DataUsage", "IndexUsage"],
        aggregation: Aggregation::Average,
        unit: DashboardUnit::Bytes,
        split: SplitBy::Metric,
        filter: None,
        min_interval_seconds: 300.0,
    },
    PanelSpec {
        id: "latency",
        title: "Server-side Latency",
        subtitle: "Time inside the service, direct and through the gateway.",
        metrics: &["ServerSideLatencyDirect", "ServerSideLatencyGateway"],
        aggregation: Aggregation::Average,
        unit: DashboardUnit::Milliseconds,
        split: SplitBy::Metric,
        filter: None,
        min_interval_seconds: 60.0,
    },
    PanelSpec {
        id: "availability",
        title: "Service Availability",
        subtitle: "Successful requests as a share of all of them.",
        metrics: &["ServiceAvailability"],
        aggregation: Aggregation::Average,
        unit: DashboardUnit::Percent,
        // Azure Monitor only offers this one hourly; a finer interval is a 400.
        min_interval_seconds: 3600.0,
        split: SplitBy::Metric,
        filter: None,
    },
];

/// A friendly name for a metric, used to label a series in a panel that plots
/// more than one.
fn metric_label(metric: &str) -> String {
    match metric
        .replace([' ', '-', '_'], "")
        .to_ascii_lowercase()
        .as_str()
    {
        "datausage" => "Data",
        "indexusage" => "Index",
        "serversidelatencydirect" => "Direct",
        "serversidelatencygateway" => "Gateway",
        "serviceavailability" => "Availability",
        "normalizedruconsumption" => "Normalized RU",
        "totalrequests" | "totalrequestspreview" => "Requests",
        "totalrequestunits" => "Request units",
        _ => metric,
    }
    .to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashboardPoint {
    pub timestamp: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashboardSeries {
    pub label: String,
    pub points: Vec<DashboardPoint>,
    /// The number the legend shows: the last bucket for a gauge, the window's
    /// sum for a counter.
    pub headline: f64,
    pub peak: f64,
    pub total: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DashboardPanel {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub unit: DashboardUnit,
    pub aggregation: Aggregation,
    /// The bucket actually used, which can be coarser than the one requested.
    pub interval: String,
    pub series: Vec<DashboardSeries>,
    /// Series dropped past [`MAX_SERIES`], so the UI can say how many.
    pub series_truncated: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountDashboard {
    pub account_name: String,
    pub timespan: String,
    pub interval: String,
    pub panels: Vec<DashboardPanel>,
    /// Panels that could not be read, with the reason. Present so a missing
    /// panel is visibly missing rather than silently absent.
    pub degraded: Vec<String>,
}

/// Seconds in the ISO 8601 durations Azure Monitor accepts.
///
/// Shared with the load advisor's parser, which is the same grammar.
pub fn interval_seconds(interval: &str) -> Option<f64> {
    crate::load_advisor::interval_seconds(interval)
}

/// The interval to request for a panel: the caller's, unless the metric only
/// supports something coarser.
pub fn interval_for(spec: &PanelSpec, requested: &str) -> String {
    let requested_seconds = interval_seconds(requested).unwrap_or(60.0);
    if requested_seconds >= spec.min_interval_seconds {
        return requested.to_string();
    }
    if spec.min_interval_seconds >= 3600.0 {
        format!("PT{}H", (spec.min_interval_seconds / 3600.0).ceil() as u64)
    } else {
        format!("PT{}M", (spec.min_interval_seconds / 60.0).ceil() as u64)
    }
}

/// One bucket of a series being built: its timestamp, the value so far, and how
/// many points have been folded into it.
type Bucket = (String, f64, usize);

/// Turns the flattened points of one metric read into a panel.
pub fn build_panel(
    spec: &PanelSpec,
    interval: &str,
    points: &[UsageMetricPoint],
) -> DashboardPanel {
    // Insertion-ordered so a panel's series keep the order Azure returned them
    // until they are ranked, which makes the shaping deterministic in tests.
    let mut series: Vec<(String, Vec<Bucket>)> = Vec::new();

    for point in points {
        let Some(label) = spec.split.label(point) else {
            continue;
        };
        let Some(value) = spec.aggregation.value(point) else {
            continue;
        };

        let bucket = match series.iter_mut().find(|(name, _)| *name == label) {
            Some((_, bucket)) => bucket,
            None => {
                series.push((label, Vec::new()));
                &mut series.last_mut().expect("just pushed").1
            }
        };

        match bucket.iter_mut().find(|(at, _, _)| *at == point.timestamp) {
            Some((_, current, seen)) => {
                *current = spec.aggregation.combine(*current, value, *seen);
                *seen += 1;
            }
            None => bucket.push((point.timestamp.clone(), value, 1)),
        }
    }

    let mut built: Vec<DashboardSeries> = series
        .into_iter()
        .map(|(label, mut bucket)| {
            bucket.sort_by(|a, b| a.0.cmp(&b.0));
            let points: Vec<DashboardPoint> = bucket
                .into_iter()
                .map(|(timestamp, value, _)| DashboardPoint { timestamp, value })
                .collect();

            let total = points.iter().map(|p| p.value).sum();
            let peak = points
                .iter()
                .map(|p| p.value)
                .fold(f64::NEG_INFINITY, f64::max);
            // A counter's story is its total over the window; a gauge's is
            // where it stands now.
            let headline = match spec.aggregation {
                Aggregation::Total => total,
                Aggregation::Average => points.last().map(|p| p.value).unwrap_or(0.0),
                Aggregation::Maximum => {
                    if peak.is_finite() {
                        peak
                    } else {
                        0.0
                    }
                }
            };

            DashboardSeries {
                label,
                points,
                headline,
                peak: if peak.is_finite() { peak } else { 0.0 },
                total,
            }
        })
        .filter(|series| !series.points.is_empty())
        .collect();

    // Ranked by what the panel is read for, so the ten that survive truncation
    // are the ten worth seeing.
    built.sort_by(|a, b| match spec.aggregation {
        Aggregation::Total => b.total.total_cmp(&a.total).then(a.label.cmp(&b.label)),
        _ => b.peak.total_cmp(&a.peak).then(a.label.cmp(&b.label)),
    });

    let series_truncated = built.len().saturating_sub(MAX_SERIES);
    built.truncate(MAX_SERIES);

    DashboardPanel {
        id: spec.id.to_string(),
        title: spec.title.to_string(),
        subtitle: spec.subtitle.to_string(),
        unit: spec.unit,
        aggregation: spec.aggregation,
        interval: interval.to_string(),
        series: built,
        series_truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(metric: &str, timestamp: &str) -> UsageMetricPoint {
        UsageMetricPoint {
            timestamp: timestamp.to_string(),
            metric: metric.to_string(),
            unit: None,
            total: None,
            average: None,
            maximum: None,
            count: None,
            database: None,
            container: None,
            operation: None,
            status_code: None,
            region: None,
        }
    }

    fn spec(id: &str) -> &'static PanelSpec {
        PANELS
            .iter()
            .find(|spec| spec.id == id)
            .expect("panel must exist")
    }

    #[test]
    fn requests_are_split_by_status_code_and_summed_over_the_window() {
        let points = vec![
            UsageMetricPoint {
                status_code: Some("200".to_string()),
                total: Some(700.0),
                ..point("TotalRequests", "2026-07-30T10:00:00Z")
            },
            UsageMetricPoint {
                status_code: Some("200".to_string()),
                total: Some(100.0),
                ..point("TotalRequests", "2026-07-30T11:00:00Z")
            },
            UsageMetricPoint {
                status_code: Some("429".to_string()),
                total: Some(39.0),
                ..point("TotalRequests", "2026-07-30T10:00:00Z")
            },
        ];

        let panel = build_panel(spec("requests"), "PT1H", &points);

        assert_eq!(panel.series.len(), 2);
        assert_eq!(panel.series[0].label, "200");
        assert_eq!(panel.series[0].headline, 800.0);
        assert_eq!(panel.series[0].points.len(), 2);
        assert_eq!(panel.series[1].label, "429");
        assert_eq!(panel.series[1].headline, 39.0);
    }

    #[test]
    fn a_bucket_split_across_regions_is_summed_once_for_a_counter() {
        let points = vec![
            UsageMetricPoint {
                status_code: Some("200".to_string()),
                region: Some("West Europe".to_string()),
                total: Some(10.0),
                ..point("TotalRequests", "2026-07-30T10:00:00Z")
            },
            UsageMetricPoint {
                status_code: Some("200".to_string()),
                region: Some("East US".to_string()),
                total: Some(15.0),
                ..point("TotalRequests", "2026-07-30T10:00:00Z")
            },
        ];

        let panel = build_panel(spec("requests"), "PT1H", &points);

        assert_eq!(panel.series[0].points.len(), 1);
        assert_eq!(panel.series[0].points[0].value, 25.0);
    }

    #[test]
    fn a_percentage_split_across_regions_is_not_summed() {
        // Two regions each at 60% is 60%, never 120%.
        let points = vec![
            UsageMetricPoint {
                container: Some("items".to_string()),
                region: Some("West Europe".to_string()),
                maximum: Some(60.0),
                ..point("NormalizedRUConsumption", "2026-07-30T10:00:00Z")
            },
            UsageMetricPoint {
                container: Some("items".to_string()),
                region: Some("East US".to_string()),
                maximum: Some(45.0),
                ..point("NormalizedRUConsumption", "2026-07-30T10:00:00Z")
            },
        ];

        let panel = build_panel(spec("normalized_ru"), "PT1H", &points);

        assert_eq!(panel.series[0].points[0].value, 60.0);
        assert_eq!(panel.series[0].headline, 60.0);
    }

    #[test]
    fn a_gauge_reports_where_it_stands_now_rather_than_a_sum() {
        let points = vec![
            UsageMetricPoint {
                average: Some(100.0),
                ..point("DataUsage", "2026-07-30T10:00:00Z")
            },
            UsageMetricPoint {
                average: Some(180.0),
                ..point("DataUsage", "2026-07-30T11:00:00Z")
            },
        ];

        let panel = build_panel(spec("storage"), "PT1H", &points);

        assert_eq!(panel.series[0].label, "Data");
        assert_eq!(panel.series[0].headline, 180.0);
        assert_eq!(panel.series[0].peak, 180.0);
    }

    #[test]
    fn a_multi_metric_panel_is_one_series_per_metric() {
        let points = vec![
            UsageMetricPoint {
                average: Some(2.2),
                ..point("ServerSideLatencyDirect", "2026-07-30T10:00:00Z")
            },
            UsageMetricPoint {
                average: Some(11.8),
                ..point("ServerSideLatencyGateway", "2026-07-30T10:00:00Z")
            },
        ];

        let panel = build_panel(spec("latency"), "PT1H", &points);

        let labels: Vec<&str> = panel.series.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, vec!["Gateway", "Direct"]);
    }

    #[test]
    fn points_that_carry_no_value_for_the_split_are_dropped() {
        // An account that does not return the dimension would otherwise produce
        // a single unnamed series that looks like a real collection.
        let points = vec![UsageMetricPoint {
            maximum: Some(50.0),
            ..point("NormalizedRUConsumption", "2026-07-30T10:00:00Z")
        }];

        let panel = build_panel(spec("normalized_ru"), "PT1H", &points);

        assert!(panel.series.is_empty());
    }

    #[test]
    fn series_are_ranked_and_the_tail_is_counted() {
        let points: Vec<UsageMetricPoint> = (0..13)
            .map(|index| UsageMetricPoint {
                container: Some(format!("c{index:02}")),
                maximum: Some(index as f64),
                ..point("NormalizedRUConsumption", "2026-07-30T10:00:00Z")
            })
            .collect();

        let panel = build_panel(spec("normalized_ru"), "PT1H", &points);

        assert_eq!(panel.series.len(), MAX_SERIES);
        assert_eq!(panel.series_truncated, 3);
        assert_eq!(panel.series[0].label, "c12");
        assert_eq!(panel.series[MAX_SERIES - 1].label, "c03");
    }

    #[test]
    fn points_are_ordered_by_time_whatever_order_they_arrived_in() {
        let points = vec![
            UsageMetricPoint {
                status_code: Some("200".to_string()),
                total: Some(2.0),
                ..point("TotalRequests", "2026-07-30T11:00:00Z")
            },
            UsageMetricPoint {
                status_code: Some("200".to_string()),
                total: Some(1.0),
                ..point("TotalRequests", "2026-07-30T10:00:00Z")
            },
        ];

        let panel = build_panel(spec("requests"), "PT1H", &points);

        let values: Vec<f64> = panel.series[0].points.iter().map(|p| p.value).collect();
        assert_eq!(values, vec![1.0, 2.0]);
    }

    #[test]
    fn a_panel_is_never_asked_for_a_finer_interval_than_its_metric_supports() {
        // ServiceAvailability is hourly; asking for five minutes is a 400 that
        // would drop the panel rather than degrade it.
        assert_eq!(interval_for(spec("availability"), "PT5M"), "PT1H");
        assert_eq!(interval_for(spec("availability"), "PT1H"), "PT1H");
        assert_eq!(interval_for(spec("requests"), "PT5M"), "PT5M");
        assert_eq!(interval_for(spec("storage"), "PT1M"), "PT5M");
    }

    #[test]
    fn every_panel_asks_for_a_split_it_can_read_back() {
        // The `$filter` asks Azure Monitor to split by a dimension, and the
        // labelling reads that same dimension off the flattened point. If the
        // two ever disagree the panel comes back empty, so they are checked
        // against each other rather than trusted.
        for spec in PANELS {
            match spec.split {
                SplitBy::Collection => {
                    assert_eq!(spec.split.filter_clause(), Some("CollectionName eq '*'"))
                }
                SplitBy::StatusCode => {
                    assert_eq!(spec.split.filter_clause(), Some("StatusCode eq '*'"))
                }
                SplitBy::Metric => {
                    assert_eq!(spec.split.filter_clause(), None);
                    assert!(
                        !spec.metrics.is_empty(),
                        "{} splits by metric but names none",
                        spec.id
                    );
                }
            }
        }
    }
}
