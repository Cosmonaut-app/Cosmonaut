//! Turns an account's load metrics into ranked, actionable findings.
//!
//! The Usage dialog already draws Azure Monitor's series, but a chart of
//! normalized RU consumption only helps someone who already knows that a peak
//! near 100% with a low average means one partition is hot, or that index
//! storage running at half of data storage means the container is indexing
//! fields nobody queries. This module encodes those readings.
//!
//! Everything here is a pure function over already-fetched metrics, so the
//! thresholds can be exercised without a subscription. [`crate::commands`] owns
//! the fetching.

use serde::{Deserialize, Serialize};

use crate::models::{ThroughputConfig, UsageMetricPoint};

/// Normalized RU consumption at or above this is saturation: the partition is
/// spending its whole budget and requests are about to be throttled.
const NORMALIZED_SATURATED: f64 = 100.0;
/// Sustained consumption above this leaves no room for a traffic spike.
const NORMALIZED_HOT: f64 = 80.0;

/// How much hotter the busiest partition has to run than the average one before
/// the split is worth reporting.
///
/// Cosmos spreads a container over physical partitions and bills each one its
/// own budget, so the hottest is what throttles. A ratio of 2 on a container
/// with several partitions is ordinary skew; 3 means most of the provisioned
/// throughput is unreachable by the partition that needs it.
const HOT_PARTITION_RATIO: f64 = 3.0;
/// Skew below this peak is arithmetic, not a problem — a container idling at 2%
/// on one partition and 0.5% on another has a ratio of 4 and no symptom.
const HOT_PARTITION_MIN_PEAK: f64 = 40.0;

/// Throttling below this rate is the client retrying normally; above it, callers
/// are seeing added latency.
const THROTTLE_WARN_RATE: f64 = 0.01;
/// Above this the workload is shaped by the throttling rather than by its own
/// demand.
const THROTTLE_CRITICAL_RATE: f64 = 0.05;

/// Peak usage below this fraction of the provisioned budget is paid-for
/// headroom nobody is using.
const OVERPROVISIONED_PEAK: f64 = 0.4;

/// Peak-to-average ratio above which a manually provisioned container is paying
/// peak prices for a load that is mostly idle.
const SPIKY_RATIO: f64 = 3.0;
/// Peak-to-average ratio below which autoscale's 1.5x rate buys nothing.
const FLAT_RATIO: f64 = 1.3;
/// Autoscale only loses to manual provisioning once the container actually uses
/// its budget; a flat but idle container is cheap either way.
const FLAT_MIN_UTILIZATION: f64 = 0.5;

/// Index storage above this fraction of data storage means the container is
/// indexing paths that queries never filter on.
const INDEX_OVERHEAD_RATIO: f64 = 0.35;

/// Share of requests that must be writes before indexing every path is worth
/// calling out: indexing cost is paid on write, not on read.
const WRITE_HEAVY_SHARE: f64 = 0.5;

/// Growth across the window that turns "noise" into "trend".
const RU_TREND_RATE: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadSeverity {
    /// Costing money or failing requests right now.
    Critical,
    /// Will cost money or fail requests under a little more load.
    Warning,
    /// Worth knowing, nothing to do today.
    Info,
}

impl LoadSeverity {
    /// Sort weight, most urgent first.
    fn rank(self) -> u8 {
        match self {
            LoadSeverity::Critical => 0,
            LoadSeverity::Warning => 1,
            LoadSeverity::Info => 2,
        }
    }
}

/// Where the UI should send someone who wants to act on a finding.
///
/// The advisor deliberately does not change anything itself: every one of these
/// is a destructive or billable operation, and the screens that perform them
/// already exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadAction {
    /// Open the throughput editor for this scope.
    Throughput,
    /// Open the indexing policy editor.
    IndexingPolicy,
    /// The partition key is fixed at creation; this means recreate.
    PartitionKey,
    /// Open the insights dashboard, where per-query RU lives.
    Queries,
}

/// A number the finding is built on, shown so the reading can be checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadEvidence {
    pub label: String,
    pub value: String,
}

impl LoadEvidence {
    fn new(label: &str, value: impl Into<String>) -> Self {
        Self {
            label: label.to_string(),
            value: value.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadFinding {
    /// Stable identifier, so the UI can key off it without matching prose.
    pub code: String,
    pub severity: LoadSeverity,
    pub title: String,
    /// What the metrics say.
    pub detail: String,
    /// What to do about it.
    pub recommendation: String,
    pub evidence: Vec<LoadEvidence>,
    pub action: Option<LoadAction>,
}

/// Requests and RU attributed to one kind of operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationShare {
    pub operation: String,
    pub requests: f64,
    /// Fraction of all requests in the window.
    pub share: f64,
}

/// The headline numbers every finding is derived from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LoadSummary {
    /// Datapoints the report is built from, across every metric.
    pub sample_count: usize,
    /// Length of one Azure Monitor bucket, needed to turn totals into rates.
    pub interval_seconds: f64,
    pub total_request_units: f64,
    pub peak_ru_per_second: Option<f64>,
    pub avg_ru_per_second: Option<f64>,
    pub total_requests: f64,
    pub throttled_requests: f64,
    /// Fraction of requests answered with 429. `None` when the split was not
    /// available, which is not the same as zero.
    pub throttle_rate: Option<f64>,
    /// Hottest partition's consumption, as a percentage of its own budget.
    pub peak_normalized_ru: Option<f64>,
    /// Mean partition's consumption, same scale.
    pub avg_normalized_ru: Option<f64>,
    pub data_bytes: Option<f64>,
    pub index_bytes: Option<f64>,
    /// Provisioned throughput for the scope, when it could be read.
    pub throughput: Option<ThroughputConfig>,
    /// Ceiling the workload is measured against: the manual value, or the
    /// autoscale maximum.
    pub provisioned_ru: Option<f64>,
    pub operation_mix: Vec<OperationShare>,
    /// Share of requests that write. `None` when the operation split was not
    /// available.
    pub write_share: Option<f64>,
}

/// Container facts the metrics alone cannot supply.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContainerContext {
    pub partition_key_paths: Vec<String>,
    pub indexing_mode: Option<String>,
    /// Whether the policy indexes `/*`.
    pub indexes_wildcard: bool,
    /// Excluded paths, ignoring the `_etag` exclusion every container carries.
    pub meaningful_excluded_paths: usize,
    pub composite_index_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadReport {
    pub timespan: String,
    pub interval: String,
    pub scope: String,
    pub summary: LoadSummary,
    pub findings: Vec<LoadFinding>,
    /// Set when a metric the advisor wanted could not be read, so the UI can say
    /// which conclusions are missing rather than implying everything is fine.
    pub degraded: Vec<String>,
}

/// Canonical metric name, collapsing the preview and legacy spellings Azure
/// Monitor still returns for some accounts.
pub fn canonical_metric(metric: &str) -> String {
    let normalized: String = metric
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();

    match normalized.as_str() {
        "totalrequests" | "totalrequestspreview" | "requestcount" | "sqlrequests" => {
            "TotalRequests"
        }
        "totalrequestunits" | "totalrequestunitspreview" | "requestunits" => "TotalRequestUnits",
        "normalizedruconsumption" => "NormalizedRUConsumption",
        "datausage" => "DataUsage",
        "indexusage" => "IndexUsage",
        _ => metric,
    }
    .to_string()
}

/// Seconds in an ISO 8601 duration of the shape Azure Monitor accepts (`PT5M`,
/// `PT1H`, `P1D`).
pub fn interval_seconds(interval: &str) -> Option<f64> {
    let trimmed = interval.trim().to_ascii_uppercase();
    let rest = trimmed.strip_prefix('P')?;
    let (date_part, time_part) = match rest.split_once('T') {
        Some((date, time)) => (date, time),
        None => (rest, ""),
    };

    let mut seconds = 0.0;
    let mut number = String::new();

    for (part, units) in [
        (date_part, [('D', 86400.0), ('W', 604800.0)].as_slice()),
        (
            time_part,
            [('H', 3600.0), ('M', 60.0), ('S', 1.0)].as_slice(),
        ),
    ] {
        for ch in part.chars() {
            if ch.is_ascii_digit() || ch == '.' {
                number.push(ch);
                continue;
            }
            let unit = units.iter().find(|(symbol, _)| *symbol == ch)?;
            seconds += number.parse::<f64>().ok()? * unit.1;
            number.clear();
        }
        // A trailing number with no unit is malformed rather than a default.
        if !number.is_empty() {
            return None;
        }
    }

    (seconds > 0.0).then_some(seconds)
}

fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

fn max_of(values: &[f64]) -> Option<f64> {
    values
        .iter()
        .copied()
        .fold(None, |acc: Option<f64>, value| {
            Some(acc.map_or(value, |current| current.max(value)))
        })
}

/// The number a point carries for a summed metric.
fn total_value(point: &UsageMetricPoint) -> Option<f64> {
    point.total.or(point.count)
}

/// Whether an operation name writes.
///
/// Azure Monitor's `OperationType` dimension uses the data-plane operation
/// names; anything that is not a read, query or head changes data and therefore
/// pays indexing cost.
fn is_write_operation(operation: &str) -> bool {
    matches!(
        operation.to_ascii_lowercase().as_str(),
        "create"
            | "upsert"
            | "replace"
            | "delete"
            | "patch"
            | "execute"
            | "executejavascript"
            | "bulk"
    )
}

/// Fraction by which a series grew from its first half to its second.
///
/// Halves rather than a fitted slope: the window can be as short as twelve
/// buckets, and a least-squares line over twelve noisy points reports a trend
/// for anything.
fn growth_rate(series: &[f64]) -> Option<f64> {
    if series.len() < 4 {
        return None;
    }
    let split = series.len() / 2;
    let baseline = mean(&series[..split])?;
    let recent = mean(&series[split..])?;
    (baseline > 0.0).then_some((recent - baseline) / baseline)
}

fn format_ru(value: f64) -> String {
    if value >= 100.0 {
        format!("{:.0} RU/s", value)
    } else {
        format!("{:.1} RU/s", value)
    }
}

fn format_bytes(value: f64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if value >= GB {
        format!("{:.2} GB", value / GB)
    } else if value >= MB {
        format!("{:.1} MB", value / MB)
    } else {
        format!("{:.0} B", value)
    }
}

fn format_percent(fraction: f64) -> String {
    format!("{:.1}%", fraction * 100.0)
}

/// Points for one canonical metric, in timestamp order.
fn series_for<'a>(points: &'a [UsageMetricPoint], metric: &str) -> Vec<&'a UsageMetricPoint> {
    let mut selected: Vec<&UsageMetricPoint> = points
        .iter()
        .filter(|point| canonical_metric(&point.metric) == metric)
        .collect();
    selected.sort_by(|a, b| a.timestamp.cmp(&b.timestamp));
    selected
}

/// Sums a summed metric per timestamp, so a scope split across regions or
/// status codes is counted once per bucket rather than once per series.
fn totals_by_timestamp(points: &[&UsageMetricPoint]) -> Vec<f64> {
    let mut buckets: Vec<(String, f64)> = Vec::new();
    for point in points {
        let Some(value) = total_value(point) else {
            continue;
        };
        match buckets.last_mut() {
            Some((timestamp, sum)) if *timestamp == point.timestamp => *sum += value,
            _ => buckets.push((point.timestamp.clone(), value)),
        }
    }
    buckets.into_iter().map(|(_, sum)| sum).collect()
}

pub fn build_summary(
    points: &[UsageMetricPoint],
    interval: &str,
    throughput: Option<ThroughputConfig>,
) -> LoadSummary {
    let seconds = interval_seconds(interval).unwrap_or(60.0);

    let ru_points = series_for(points, "TotalRequestUnits");
    let ru_totals = totals_by_timestamp(&ru_points);
    let ru_per_second: Vec<f64> = ru_totals.iter().map(|total| total / seconds).collect();

    let request_points = series_for(points, "TotalRequests");
    let total_requests: f64 = request_points.iter().filter_map(|p| total_value(p)).sum();
    // A missing StatusCode split is reported as "unknown", not as "no
    // throttling": the difference decides whether a clean report means anything.
    let has_status_split = request_points
        .iter()
        .any(|point| point.status_code.is_some());
    let throttled_requests: f64 = request_points
        .iter()
        .filter(|point| point.status_code.as_deref() == Some("429"))
        .filter_map(|p| total_value(p))
        .sum();

    let normalized = series_for(points, "NormalizedRUConsumption");
    let normalized_max: Vec<f64> = normalized
        .iter()
        .filter_map(|point| point.maximum.or(point.average))
        .collect();
    let normalized_avg: Vec<f64> = normalized
        .iter()
        .filter_map(|point| point.average.or(point.maximum))
        .collect();

    let latest_gauge = |metric: &str| -> Option<f64> {
        series_for(points, metric)
            .last()
            .and_then(|point| point.maximum.or(point.average).or(point.total))
    };

    let mut operation_totals: Vec<(String, f64)> = Vec::new();
    for point in &request_points {
        let Some(operation) = point.operation.as_deref().map(str::trim) else {
            continue;
        };
        if operation.is_empty() {
            continue;
        }
        let Some(value) = total_value(point) else {
            continue;
        };
        match operation_totals
            .iter_mut()
            .find(|(name, _)| name == operation)
        {
            Some((_, sum)) => *sum += value,
            None => operation_totals.push((operation.to_string(), value)),
        }
    }
    let operation_requests: f64 = operation_totals.iter().map(|(_, value)| value).sum();
    let mut operation_mix: Vec<OperationShare> = operation_totals
        .iter()
        .map(|(operation, requests)| OperationShare {
            operation: operation.clone(),
            requests: *requests,
            share: if operation_requests > 0.0 {
                requests / operation_requests
            } else {
                0.0
            },
        })
        .collect();
    operation_mix.sort_by(|a, b| b.requests.total_cmp(&a.requests));

    let write_share = (operation_requests > 0.0).then(|| {
        operation_totals
            .iter()
            .filter(|(operation, _)| is_write_operation(operation))
            .map(|(_, value)| value)
            .sum::<f64>()
            / operation_requests
    });

    let provisioned_ru = throughput.as_ref().map(|config| match config {
        ThroughputConfig::Manual { rus } => *rus as f64,
        ThroughputConfig::Autoscale { max_rus } => *max_rus as f64,
    });

    LoadSummary {
        sample_count: points.len(),
        interval_seconds: seconds,
        total_request_units: ru_totals.iter().sum(),
        peak_ru_per_second: max_of(&ru_per_second),
        avg_ru_per_second: mean(&ru_per_second),
        total_requests,
        throttled_requests,
        throttle_rate: (has_status_split && total_requests > 0.0)
            .then_some(throttled_requests / total_requests),
        peak_normalized_ru: max_of(&normalized_max),
        avg_normalized_ru: mean(&normalized_avg),
        data_bytes: latest_gauge("DataUsage"),
        index_bytes: latest_gauge("IndexUsage"),
        throughput,
        provisioned_ru,
        operation_mix,
        write_share,
    }
}

/// Reads the summary and the container's shape into findings, most urgent first.
pub fn build_findings(
    summary: &LoadSummary,
    context: &ContainerContext,
    ru_per_second_series: &[f64],
) -> Vec<LoadFinding> {
    let mut findings = Vec::new();

    throttling_finding(summary, &mut findings);
    saturation_finding(summary, &mut findings);
    hot_partition_finding(summary, context, &mut findings);
    throughput_shape_findings(summary, &mut findings);
    index_overhead_finding(summary, context, &mut findings);
    write_heavy_indexing_finding(summary, context, &mut findings);
    trend_finding(summary, ru_per_second_series, &mut findings);
    operation_mix_finding(summary, &mut findings);

    findings.sort_by_key(|finding| finding.severity.rank());
    findings
}

fn throttling_finding(summary: &LoadSummary, findings: &mut Vec<LoadFinding>) {
    let Some(rate) = summary.throttle_rate else {
        return;
    };
    if summary.throttled_requests <= 0.0 {
        return;
    }

    let severity = if rate >= THROTTLE_CRITICAL_RATE {
        LoadSeverity::Critical
    } else if rate >= THROTTLE_WARN_RATE {
        LoadSeverity::Warning
    } else {
        LoadSeverity::Info
    };

    findings.push(LoadFinding {
        code: "throttling".to_string(),
        severity,
        title: format!("{} of requests were throttled", format_percent(rate)),
        detail: format!(
            "{:.0} of {:.0} requests came back 429. Every one of those was retried by the SDK, so \
             the cost shows up as latency rather than as an error.",
            summary.throttled_requests, summary.total_requests
        ),
        recommendation: if summary.peak_normalized_ru.unwrap_or(0.0) >= NORMALIZED_SATURATED {
            "The hottest partition is at its budget. Raise throughput, or spread the load with a \
             partition key that divides the hot documents."
                .to_string()
        } else {
            "Throughput is being exhausted in bursts rather than steadily. Autoscale absorbs that \
             without paying for the peak all day."
                .to_string()
        },
        evidence: vec![
            LoadEvidence::new("Throttled", format!("{:.0}", summary.throttled_requests)),
            LoadEvidence::new("Requests", format!("{:.0}", summary.total_requests)),
            LoadEvidence::new("Rate", format_percent(rate)),
        ],
        action: Some(LoadAction::Throughput),
    });
}

fn saturation_finding(summary: &LoadSummary, findings: &mut Vec<LoadFinding>) {
    let Some(peak) = summary.peak_normalized_ru else {
        return;
    };
    if peak < NORMALIZED_HOT {
        return;
    }

    let saturated = peak >= NORMALIZED_SATURATED;
    findings.push(LoadFinding {
        code: "ru_saturation".to_string(),
        severity: if saturated {
            LoadSeverity::Critical
        } else {
            LoadSeverity::Warning
        },
        title: format!("Normalized RU consumption peaked at {:.0}%", peak),
        detail: if saturated {
            "A partition spent at least one interval using its entire budget. Requests to it are \
             throttled from that point until the interval rolls over."
                .to_string()
        } else {
            "A partition is running close enough to its budget that an ordinary traffic spike \
             will throttle it."
                .to_string()
        },
        recommendation:
            "Normalized consumption is per partition, so adding RU/s only helps if the load is \
             spread across partitions. Check the split before raising throughput."
                .to_string(),
        evidence: vec![
            LoadEvidence::new("Peak", format!("{:.0}%", peak)),
            LoadEvidence::new(
                "Average",
                summary
                    .avg_normalized_ru
                    .map_or("—".to_string(), |value| format!("{:.0}%", value)),
            ),
        ],
        action: Some(LoadAction::Throughput),
    });
}

fn hot_partition_finding(
    summary: &LoadSummary,
    context: &ContainerContext,
    findings: &mut Vec<LoadFinding>,
) {
    let (Some(peak), Some(avg)) = (summary.peak_normalized_ru, summary.avg_normalized_ru) else {
        return;
    };
    if peak < HOT_PARTITION_MIN_PEAK || avg <= 0.0 {
        return;
    }
    let ratio = peak / avg;
    if ratio < HOT_PARTITION_RATIO {
        return;
    }

    let key = if context.partition_key_paths.is_empty() {
        "the partition key".to_string()
    } else {
        context.partition_key_paths.join(", ")
    };

    findings.push(LoadFinding {
        code: "hot_partition".to_string(),
        severity: LoadSeverity::Warning,
        title: format!("One partition runs {:.1}x hotter than average", ratio),
        detail: format!(
            "The busiest partition peaked at {:.0}% of its budget while the average partition sat \
             at {:.0}%. Throughput is provisioned for the container but consumed per partition, so \
             most of what is paid for cannot be reached by the partition that needs it.",
            peak, avg
        ),
        recommendation: format!(
            "Check the value distribution of {key}. A key with few distinct values, or one where a \
             single tenant dominates, concentrates load; a synthetic key that appends a suffix \
             spreads it. The partition key is fixed at creation, so this means recreating the \
             container."
        ),
        evidence: vec![
            LoadEvidence::new("Hottest partition", format!("{:.0}%", peak)),
            LoadEvidence::new("Average partition", format!("{:.0}%", avg)),
            LoadEvidence::new("Partition key", key),
        ],
        action: Some(LoadAction::PartitionKey),
    });
}

fn throughput_shape_findings(summary: &LoadSummary, findings: &mut Vec<LoadFinding>) {
    let (Some(provisioned), Some(peak), Some(avg)) = (
        summary.provisioned_ru,
        summary.peak_ru_per_second,
        summary.avg_ru_per_second,
    ) else {
        return;
    };
    if provisioned <= 0.0 || peak <= 0.0 {
        return;
    }

    let peak_utilization = peak / provisioned;
    let avg_utilization = avg / provisioned;
    let spikiness = if avg > 0.0 { peak / avg } else { f64::INFINITY };
    let throttled = summary.throttled_requests > 0.0;
    let manual = matches!(summary.throughput, Some(ThroughputConfig::Manual { .. }));

    if !throttled && peak_utilization < OVERPROVISIONED_PEAK {
        findings.push(LoadFinding {
            code: "overprovisioned".to_string(),
            severity: LoadSeverity::Info,
            title: format!(
                "Peak load used {} of {} provisioned",
                format_percent(peak_utilization),
                format_ru(provisioned)
            ),
            detail: format!(
                "The busiest interval in the window reached {}. The rest is billed and idle.",
                format_ru(peak)
            ),
            recommendation: if manual {
                "Autoscale bills a tenth of the maximum while idle and costs 1.5x per RU at the \
                 top, so it wins whenever peak usage is well under the provisioned floor."
                    .to_string()
            } else {
                "The autoscale maximum can come down: it only needs to clear the observed peak \
                 with room for growth."
                    .to_string()
            },
            evidence: vec![
                LoadEvidence::new("Peak", format_ru(peak)),
                LoadEvidence::new("Average", format_ru(avg)),
                LoadEvidence::new("Provisioned", format_ru(provisioned)),
            ],
            action: Some(LoadAction::Throughput),
        });
    }

    if manual && spikiness >= SPIKY_RATIO {
        findings.push(LoadFinding {
            code: "autoscale_candidate".to_string(),
            severity: LoadSeverity::Info,
            title: format!("Load peaks at {:.1}x its average", spikiness),
            detail: format!(
                "Manual throughput has to be provisioned for the peak of {}, but the workload \
                 averages {}.",
                format_ru(peak),
                format_ru(avg)
            ),
            recommendation:
                "Autoscale tracks a load like this. It costs 1.5x per RU at the maximum but scales \
                 down to a tenth of it between peaks, which is cheaper than provisioning the peak \
                 continuously."
                    .to_string(),
            evidence: vec![
                LoadEvidence::new("Peak", format_ru(peak)),
                LoadEvidence::new("Average", format_ru(avg)),
                LoadEvidence::new("Ratio", format!("{:.1}x", spikiness)),
            ],
            action: Some(LoadAction::Throughput),
        });
    }

    if !manual && spikiness <= FLAT_RATIO && avg_utilization >= FLAT_MIN_UTILIZATION {
        findings.push(LoadFinding {
            code: "manual_candidate".to_string(),
            severity: LoadSeverity::Info,
            title: "Autoscale is paying a premium for a flat load".to_string(),
            detail: format!(
                "Consumption stays within {:.1}x of its average and holds {} of the maximum. \
                 Autoscale never scales down far enough to earn back its 1.5x rate.",
                spikiness,
                format_percent(avg_utilization)
            ),
            recommendation: format!(
                "Manual provisioning at roughly {} covers this load at the standard rate.",
                format_ru((peak * 1.2 / 100.0).ceil() * 100.0)
            ),
            evidence: vec![
                LoadEvidence::new("Average", format_ru(avg)),
                LoadEvidence::new("Peak", format_ru(peak)),
                LoadEvidence::new("Autoscale maximum", format_ru(provisioned)),
            ],
            action: Some(LoadAction::Throughput),
        });
    }
}

fn index_overhead_finding(
    summary: &LoadSummary,
    context: &ContainerContext,
    findings: &mut Vec<LoadFinding>,
) {
    let (Some(data), Some(index)) = (summary.data_bytes, summary.index_bytes) else {
        return;
    };
    if data <= 0.0 {
        return;
    }
    let ratio = index / data;
    if ratio < INDEX_OVERHEAD_RATIO {
        return;
    }

    findings.push(LoadFinding {
        code: "index_overhead".to_string(),
        severity: LoadSeverity::Warning,
        title: format!("Index storage is {} of data storage", format_percent(ratio)),
        detail: format!(
            "{} of index against {} of data. Every indexed path is written on every document \
             write, so this overhead is paid in RU as well as in storage.",
            format_bytes(index),
            format_bytes(data)
        ),
        recommendation: if context.indexes_wildcard && context.meaningful_excluded_paths == 0 {
            "The policy indexes `/*` with nothing excluded, so paths no query filters on are \
             being indexed. Exclude them, or switch to including only the paths queries use."
                .to_string()
        } else {
            "Compare the indexed paths against the paths queries actually filter and sort on; \
             drop the ones that appear in neither."
                .to_string()
        },
        evidence: vec![
            LoadEvidence::new("Index", format_bytes(index)),
            LoadEvidence::new("Data", format_bytes(data)),
            LoadEvidence::new("Ratio", format_percent(ratio)),
        ],
        action: Some(LoadAction::IndexingPolicy),
    });
}

fn write_heavy_indexing_finding(
    summary: &LoadSummary,
    context: &ContainerContext,
    findings: &mut Vec<LoadFinding>,
) {
    let Some(write_share) = summary.write_share else {
        return;
    };
    if write_share < WRITE_HEAVY_SHARE {
        return;
    }
    if !context.indexes_wildcard || context.meaningful_excluded_paths > 0 {
        return;
    }

    findings.push(LoadFinding {
        code: "write_heavy_wildcard_index".to_string(),
        severity: LoadSeverity::Warning,
        title: format!(
            "{} of requests write, and every path is indexed",
            format_percent(write_share)
        ),
        detail:
            "Indexing cost is charged on write. A container that indexes `/*` pays for every path \
             in every document on every insert and update, whether or not a query ever filters on \
             it."
            .to_string(),
        recommendation:
            "Exclude the paths no query uses — large blobs and free text especially. On a \
             write-dominated container this usually takes a double-digit percentage off the RU \
             charge per write."
                .to_string(),
        evidence: vec![
            LoadEvidence::new("Write share", format_percent(write_share)),
            LoadEvidence::new("Excluded paths", "0"),
            LoadEvidence::new(
                "Indexing mode",
                context.indexing_mode.clone().unwrap_or_else(|| "—".into()),
            ),
        ],
        action: Some(LoadAction::IndexingPolicy),
    });
}

fn trend_finding(summary: &LoadSummary, series: &[f64], findings: &mut Vec<LoadFinding>) {
    let Some(rate) = growth_rate(series) else {
        return;
    };
    if rate < RU_TREND_RATE {
        return;
    }

    let projected = summary.peak_ru_per_second.map(|peak| peak * (1.0 + rate));
    let headroom = match (projected, summary.provisioned_ru) {
        (Some(projected), Some(provisioned)) if provisioned > 0.0 && projected >= provisioned => {
            format!(
                " At this rate the next window's peak of about {} clears the {} provisioned.",
                format_ru(projected),
                format_ru(provisioned)
            )
        }
        _ => String::new(),
    };

    findings.push(LoadFinding {
        code: "ru_trend".to_string(),
        severity: LoadSeverity::Info,
        title: format!("RU consumption grew {} across the window", {
            format_percent(rate)
        }),
        detail: format!(
            "The second half of the window averaged {} more than the first.{headroom}",
            format_percent(rate)
        ),
        recommendation:
            "Confirm the growth is traffic rather than a query that got more expensive — the \
             insights dashboard compares RU per query over time."
                .to_string(),
        evidence: vec![
            LoadEvidence::new("Growth", format_percent(rate)),
            LoadEvidence::new(
                "Peak",
                summary
                    .peak_ru_per_second
                    .map_or("—".to_string(), format_ru),
            ),
        ],
        action: Some(LoadAction::Queries),
    });
}

fn operation_mix_finding(summary: &LoadSummary, findings: &mut Vec<LoadFinding>) {
    let query_share: f64 = summary
        .operation_mix
        .iter()
        .filter(|entry| entry.operation.eq_ignore_ascii_case("query"))
        .map(|entry| entry.share)
        .sum();

    if query_share < 0.6 || summary.total_requests <= 0.0 {
        return;
    }

    findings.push(LoadFinding {
        code: "query_dominant".to_string(),
        severity: LoadSeverity::Info,
        title: format!("{} of requests are queries", format_percent(query_share)),
        detail:
            "A query is charged for the documents it loads, not the documents it returns. A point \
             read of a known id and partition key costs 1 RU regardless of document size."
                .to_string(),
        recommendation:
            "Where the id and partition key are known, a point read replaces the query outright. \
             For the rest, an index that covers the filter keeps the document load count down."
                .to_string(),
        evidence: vec![LoadEvidence::new(
            "Query share",
            format_percent(query_share),
        )],
        action: Some(LoadAction::Queries),
    });
}

/// Builds the whole report.
pub fn analyze(
    points: &[UsageMetricPoint],
    timespan: &str,
    interval: &str,
    scope: &str,
    throughput: Option<ThroughputConfig>,
    context: &ContainerContext,
    degraded: Vec<String>,
) -> LoadReport {
    let summary = build_summary(points, interval, throughput);
    let ru_series: Vec<f64> = totals_by_timestamp(&series_for(points, "TotalRequestUnits"))
        .into_iter()
        .map(|total| total / summary.interval_seconds)
        .collect();

    let mut findings = build_findings(&summary, context, &ru_series);

    if points.is_empty() {
        findings.push(LoadFinding {
            code: "no_data".to_string(),
            severity: LoadSeverity::Info,
            title: "Azure Monitor returned no datapoints".to_string(),
            detail: "Nothing was recorded for this scope and window. A container with no traffic \
                 reports nothing at all rather than reporting zeroes."
                .to_string(),
            recommendation: "Widen the window, or check that the scope matches a container that \
                             is being used."
                .to_string(),
            evidence: Vec::new(),
            action: None,
        });
    }

    LoadReport {
        timespan: timespan.to_string(),
        interval: interval.to_string(),
        scope: scope.to_string(),
        summary,
        findings,
        degraded,
    }
}

/// Reads the parts of a container's JSON the advisor needs.
pub fn container_context(container_json: &serde_json::Value) -> ContainerContext {
    let policy = &container_json["indexingPolicy"];

    let included: Vec<&str> = policy["includedPaths"]
        .as_array()
        .map(|paths| {
            paths
                .iter()
                .filter_map(|entry| entry["path"].as_str())
                .collect()
        })
        .unwrap_or_default();

    // `_etag` is excluded by the default policy on every container, so counting
    // it would make an untouched policy look deliberately tuned.
    let meaningful_excluded_paths = policy["excludedPaths"]
        .as_array()
        .map(|paths| {
            paths
                .iter()
                .filter_map(|entry| entry["path"].as_str())
                .filter(|path| !path.contains("_etag"))
                .count()
        })
        .unwrap_or(0);

    ContainerContext {
        partition_key_paths: container_json["partitionKey"]["paths"]
            .as_array()
            .map(|paths| {
                paths
                    .iter()
                    .filter_map(|path| path.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        indexing_mode: policy["indexingMode"].as_str().map(str::to_string),
        indexes_wildcard: included.contains(&"/*"),
        meaningful_excluded_paths,
        composite_index_count: policy["compositeIndexes"]
            .as_array()
            .map(|list| list.len())
            .unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn point(metric: &str, timestamp: &str, total: Option<f64>) -> UsageMetricPoint {
        UsageMetricPoint {
            timestamp: timestamp.to_string(),
            metric: metric.to_string(),
            unit: None,
            total,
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

    fn normalized(timestamp: &str, average: f64, maximum: f64) -> UsageMetricPoint {
        UsageMetricPoint {
            average: Some(average),
            maximum: Some(maximum),
            ..point("NormalizedRUConsumption", timestamp, None)
        }
    }

    fn requests(timestamp: &str, total: f64, status: &str, operation: &str) -> UsageMetricPoint {
        UsageMetricPoint {
            status_code: Some(status.to_string()),
            operation: Some(operation.to_string()),
            ..point("TotalRequests", timestamp, Some(total))
        }
    }

    fn finding<'a>(findings: &'a [LoadFinding], code: &str) -> Option<&'a LoadFinding> {
        findings.iter().find(|finding| finding.code == code)
    }

    #[test]
    fn interval_seconds_parses_the_durations_azure_monitor_accepts() {
        assert_eq!(interval_seconds("PT5M"), Some(300.0));
        assert_eq!(interval_seconds("PT1H"), Some(3600.0));
        assert_eq!(interval_seconds("PT1M30S"), Some(90.0));
        assert_eq!(interval_seconds("P1D"), Some(86400.0));
        assert_eq!(interval_seconds("pt15m"), Some(900.0));
    }

    #[test]
    fn interval_seconds_rejects_what_it_cannot_read() {
        // A silent fallback here would rescale every RU/s number in the report.
        assert_eq!(interval_seconds("5M"), None);
        assert_eq!(interval_seconds("PT"), None);
        assert_eq!(interval_seconds("PT5"), None);
        assert_eq!(interval_seconds("PT0S"), None);
        assert_eq!(interval_seconds("PT5X"), None);
    }

    #[test]
    fn canonical_metric_collapses_the_preview_spellings() {
        assert_eq!(canonical_metric("TotalRequestsPreview"), "TotalRequests");
        assert_eq!(canonical_metric("Total Requests"), "TotalRequests");
        assert_eq!(
            canonical_metric("NormalizedRUConsumption"),
            "NormalizedRUConsumption"
        );
        assert_eq!(canonical_metric("SomethingElse"), "SomethingElse");
    }

    #[test]
    fn ru_per_second_divides_the_bucket_total_by_the_interval() {
        let points = vec![
            point("TotalRequestUnits", "2026-07-29T10:00:00Z", Some(3000.0)),
            point("TotalRequestUnits", "2026-07-29T10:05:00Z", Some(1500.0)),
        ];

        let summary = build_summary(&points, "PT5M", None);

        assert_eq!(summary.total_request_units, 4500.0);
        assert_eq!(summary.peak_ru_per_second, Some(10.0));
        assert_eq!(summary.avg_ru_per_second, Some(7.5));
    }

    #[test]
    fn series_split_across_dimensions_is_summed_once_per_bucket() {
        // Two regions reporting the same interval is one interval's load, not two.
        let mut east = point("TotalRequestUnits", "2026-07-29T10:00:00Z", Some(600.0));
        east.region = Some("East US".to_string());
        let mut west = point("TotalRequestUnits", "2026-07-29T10:00:00Z", Some(600.0));
        west.region = Some("West US".to_string());

        let summary = build_summary(&[east, west], "PT1M", None);

        assert_eq!(summary.peak_ru_per_second, Some(20.0));
        assert_eq!(summary.avg_ru_per_second, Some(20.0));
    }

    #[test]
    fn throttle_rate_is_unknown_rather_than_zero_without_the_status_split() {
        let points = vec![point("TotalRequests", "2026-07-29T10:00:00Z", Some(500.0))];

        let summary = build_summary(&points, "PT5M", None);

        assert_eq!(summary.total_requests, 500.0);
        assert_eq!(summary.throttle_rate, None);
        assert!(build_findings(&summary, &ContainerContext::default(), &[]).is_empty());
    }

    #[test]
    fn throttling_above_the_critical_rate_is_critical() {
        let points = vec![
            requests("2026-07-29T10:00:00Z", 900.0, "200", "Query"),
            requests("2026-07-29T10:00:00Z", 100.0, "429", "Query"),
        ];

        let summary = build_summary(&points, "PT5M", None);
        let findings = build_findings(&summary, &ContainerContext::default(), &[]);
        let throttling = finding(&findings, "throttling").expect("throttling finding");

        assert_eq!(summary.throttle_rate, Some(0.1));
        assert_eq!(throttling.severity, LoadSeverity::Critical);
        assert_eq!(throttling.action, Some(LoadAction::Throughput));
    }

    #[test]
    fn a_handful_of_throttles_is_informational() {
        let points = vec![
            requests("2026-07-29T10:00:00Z", 9990.0, "200", "Read"),
            requests("2026-07-29T10:00:00Z", 10.0, "429", "Read"),
        ];

        let summary = build_summary(&points, "PT5M", None);
        let findings = build_findings(&summary, &ContainerContext::default(), &[]);

        assert_eq!(
            finding(&findings, "throttling").map(|f| f.severity),
            Some(LoadSeverity::Info)
        );
    }

    #[test]
    fn a_saturated_partition_is_reported_even_without_throttles() {
        // Saturation is the leading indicator: the 429s follow in the next spike.
        let points = vec![
            normalized("2026-07-29T10:00:00Z", 30.0, 100.0),
            normalized("2026-07-29T10:05:00Z", 28.0, 96.0),
        ];

        let summary = build_summary(&points, "PT5M", None);
        let findings = build_findings(&summary, &ContainerContext::default(), &[]);

        assert_eq!(
            finding(&findings, "ru_saturation").map(|f| f.severity),
            Some(LoadSeverity::Critical)
        );
    }

    #[test]
    fn skew_names_the_partition_key_it_wants_reviewed() {
        let points = vec![
            normalized("2026-07-29T10:00:00Z", 20.0, 95.0),
            normalized("2026-07-29T10:05:00Z", 15.0, 80.0),
        ];
        let context = ContainerContext {
            partition_key_paths: vec!["/tenantId".to_string()],
            ..ContainerContext::default()
        };

        let summary = build_summary(&points, "PT5M", None);
        let hot = finding(&build_findings(&summary, &context, &[]), "hot_partition")
            .expect("hot partition finding")
            .clone();

        assert!(hot.recommendation.contains("/tenantId"));
        assert_eq!(hot.action, Some(LoadAction::PartitionKey));
    }

    #[test]
    fn an_idle_container_is_not_called_skewed() {
        // 2% against 0.4% is a ratio of 5 and nothing at all to fix.
        let points = vec![
            normalized("2026-07-29T10:00:00Z", 0.4, 2.0),
            normalized("2026-07-29T10:05:00Z", 0.3, 1.5),
        ];

        let summary = build_summary(&points, "PT5M", None);
        let findings = build_findings(&summary, &ContainerContext::default(), &[]);

        assert!(finding(&findings, "hot_partition").is_none());
        assert!(finding(&findings, "ru_saturation").is_none());
    }

    #[test]
    fn a_spiky_manual_container_is_offered_autoscale() {
        let points = vec![
            point("TotalRequestUnits", "2026-07-29T10:00:00Z", Some(60.0)),
            point("TotalRequestUnits", "2026-07-29T10:01:00Z", Some(60.0)),
            point("TotalRequestUnits", "2026-07-29T10:02:00Z", Some(60.0)),
            point("TotalRequestUnits", "2026-07-29T10:03:00Z", Some(1200.0)),
        ];

        let summary = build_summary(&points, "PT1M", Some(ThroughputConfig::Manual { rus: 400 }));
        let findings = build_findings(&summary, &ContainerContext::default(), &[]);

        assert!(finding(&findings, "autoscale_candidate").is_some());
        assert!(finding(&findings, "overprovisioned").is_some());
    }

    #[test]
    fn a_flat_busy_autoscale_container_is_offered_manual() {
        let points: Vec<UsageMetricPoint> = (0..6)
            .map(|minute| {
                point(
                    "TotalRequestUnits",
                    &format!("2026-07-29T10:0{minute}:00Z"),
                    Some(36_000.0),
                )
            })
            .collect();

        let summary = build_summary(
            &points,
            "PT1M",
            Some(ThroughputConfig::Autoscale { max_rus: 1000 }),
        );
        let findings = build_findings(&summary, &ContainerContext::default(), &[]);

        assert!(finding(&findings, "manual_candidate").is_some());
        assert!(finding(&findings, "autoscale_candidate").is_none());
    }

    #[test]
    fn overprovisioning_is_not_reported_while_requests_are_being_throttled() {
        // Peak RU/s can look low next to the provisioned total while a single
        // partition is at its budget; recommending a smaller budget there is wrong.
        let mut points = vec![
            point("TotalRequestUnits", "2026-07-29T10:00:00Z", Some(600.0)),
            point("TotalRequestUnits", "2026-07-29T10:01:00Z", Some(600.0)),
        ];
        points.push(requests("2026-07-29T10:00:00Z", 100.0, "429", "Query"));
        points.push(requests("2026-07-29T10:00:00Z", 900.0, "200", "Query"));

        let summary = build_summary(
            &points,
            "PT1M",
            Some(ThroughputConfig::Manual { rus: 10_000 }),
        );
        let findings = build_findings(&summary, &ContainerContext::default(), &[]);

        assert!(finding(&findings, "overprovisioned").is_none());
        assert!(finding(&findings, "throttling").is_some());
    }

    #[test]
    fn index_storage_running_at_half_of_data_storage_is_flagged() {
        let mut data = point("DataUsage", "2026-07-29T10:00:00Z", None);
        data.maximum = Some(2.0 * 1024.0 * 1024.0 * 1024.0);
        let mut index = point("IndexUsage", "2026-07-29T10:00:00Z", None);
        index.maximum = Some(1.0 * 1024.0 * 1024.0 * 1024.0);

        let summary = build_summary(&[data, index], "PT1H", None);
        let context = ContainerContext {
            indexes_wildcard: true,
            ..ContainerContext::default()
        };
        let overhead = finding(&build_findings(&summary, &context, &[]), "index_overhead")
            .expect("index overhead finding")
            .clone();

        assert_eq!(overhead.severity, LoadSeverity::Warning);
        assert!(overhead.recommendation.contains("`/*`"));
        assert_eq!(overhead.action, Some(LoadAction::IndexingPolicy));
    }

    #[test]
    fn a_write_heavy_container_indexing_everything_is_flagged() {
        let points = vec![
            requests("2026-07-29T10:00:00Z", 800.0, "201", "Create"),
            requests("2026-07-29T10:00:00Z", 200.0, "200", "Read"),
        ];
        let context = ContainerContext {
            indexes_wildcard: true,
            indexing_mode: Some("consistent".to_string()),
            ..ContainerContext::default()
        };

        let summary = build_summary(&points, "PT5M", None);
        let findings = build_findings(&summary, &context, &[]);

        assert_eq!(summary.write_share, Some(0.8));
        assert!(finding(&findings, "write_heavy_wildcard_index").is_some());
    }

    #[test]
    fn a_tuned_policy_is_left_alone_however_write_heavy_it_is() {
        let points = vec![requests("2026-07-29T10:00:00Z", 800.0, "201", "Create")];
        let context = ContainerContext {
            indexes_wildcard: true,
            meaningful_excluded_paths: 3,
            ..ContainerContext::default()
        };

        let summary = build_summary(&points, "PT5M", None);
        let findings = build_findings(&summary, &context, &[]);

        assert!(finding(&findings, "write_heavy_wildcard_index").is_none());
    }

    #[test]
    fn growth_across_the_window_is_reported_with_its_projection() {
        let series = vec![10.0, 10.0, 10.0, 20.0, 20.0, 20.0];
        let summary = LoadSummary {
            peak_ru_per_second: Some(20.0),
            provisioned_ru: Some(21.0),
            ..LoadSummary::default()
        };

        let findings = build_findings(&summary, &ContainerContext::default(), &series);
        let trend = finding(&findings, "ru_trend").expect("trend finding");

        assert!(trend.detail.contains("clears"));
    }

    #[test]
    fn a_short_series_is_not_a_trend() {
        let summary = LoadSummary {
            peak_ru_per_second: Some(20.0),
            ..LoadSummary::default()
        };

        let findings = build_findings(&summary, &ContainerContext::default(), &[10.0, 30.0]);

        assert!(finding(&findings, "ru_trend").is_none());
    }

    #[test]
    fn findings_come_back_most_urgent_first() {
        let mut points = vec![
            normalized("2026-07-29T10:00:00Z", 20.0, 100.0),
            requests("2026-07-29T10:00:00Z", 100.0, "429", "Query"),
            requests("2026-07-29T10:00:00Z", 900.0, "200", "Query"),
        ];
        points.push(point(
            "TotalRequestUnits",
            "2026-07-29T10:00:00Z",
            Some(60.0),
        ));

        let summary = build_summary(
            &points,
            "PT1M",
            Some(ThroughputConfig::Manual { rus: 4000 }),
        );
        let findings = build_findings(&summary, &ContainerContext::default(), &[]);

        let severities: Vec<LoadSeverity> = findings.iter().map(|f| f.severity).collect();
        let mut sorted = severities.clone();
        sorted.sort_by_key(|severity| severity.rank());
        assert_eq!(severities, sorted);
    }

    #[test]
    fn an_empty_window_says_so_instead_of_reporting_a_healthy_container() {
        let report = analyze(
            &[],
            "PT24H",
            "PT1H",
            "db / items",
            None,
            &ContainerContext::default(),
            Vec::new(),
        );

        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].code, "no_data");
        assert_eq!(report.summary.sample_count, 0);
    }

    #[test]
    fn container_context_ignores_the_default_etag_exclusion() {
        let container = json!({
            "partitionKey": { "paths": ["/tenantId"] },
            "indexingPolicy": {
                "indexingMode": "consistent",
                "includedPaths": [{ "path": "/*" }],
                "excludedPaths": [{ "path": "/\"_etag\"/?" }],
                "compositeIndexes": [[{ "path": "/a", "order": "ascending" }]]
            }
        });

        let context = container_context(&container);

        assert_eq!(context.partition_key_paths, vec!["/tenantId".to_string()]);
        assert!(context.indexes_wildcard);
        assert_eq!(context.meaningful_excluded_paths, 0);
        assert_eq!(context.composite_index_count, 1);
    }
}
