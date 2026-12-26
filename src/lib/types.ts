/**
 * How a connection authenticates against the Cosmos DB data plane.
 * `key` signs each request with the account key; `entra_id` uses the Azure
 * CLI's cached login and the account's RBAC role assignments.
 */
export type AuthMode = "key" | "entra_id";

export interface ConnectionInfo {
  id: string;
  name: string;
  endpoint: string;
  auth_mode: AuthMode;
  decryption_profile?: ConnectionDecryptionProfile | null;
  azure_resource?: CosmosAzureResource | null;
}

export interface ConnectionDecryptionProfile {
  auth_method: "azureCli";
  key_vault_key_id: string;
}

export interface CosmosAzureResource {
  id: string;
  account_name: string;
  resource_group: string;
  subscription_id?: string | null;
}

export interface AzureCliCosmosAccount {
  id: string;
  name: string;
  resourceGroup: string;
  endpoint: string;
  subscriptionId?: string | null;
}

export interface DatabaseInfo {
  id: string;
}

export type ContainerThroughputSource = "dedicated" | "shared_database" | "none";

export interface ContainerInfo {
  id: string;
  partition_key_paths: string[];
  client_encryption_policy?: ClientEncryptionPolicy | null;
}

export interface ClientEncryptionIncludedPath {
  path: string;
  client_encryption_key_id: string;
  encryption_type: string;
  encryption_algorithm: string;
}

export interface ClientEncryptionPolicy {
  included_paths: ClientEncryptionIncludedPath[];
  policy_format_version?: number | null;
}

export interface QueryRequest {
  connection_id: string;
  database: string;
  container: string;
  query: string;
  partition_key_value?: string | null;
  max_items?: number;
}

export interface QueryResult {
  documents: Record<string, unknown>[];
  count: number;
  request_charge: number;
  duration_ms: number;
  ru_per_sec: number;
  query_stats: QueryStats;
}

export interface QueryStats {
  request_charge: number;
  showing_results_from: number;
  showing_results_to: number;
  retrieved_document_count: number;
  retrieved_document_size: number;
  output_document_count: number;
  output_document_size: number;
  index_hit_document_count: number;
  index_lookup_time_ms: number;
  document_load_time_ms: number;
  query_engine_execution_time_ms: number;
  system_function_execution_time_ms: number;
  user_defined_function_execution_time_ms: number;
  document_write_time_ms: number;
  round_trips: number;
  activity_id?: string | null;
  has_more_results: boolean;
}

export interface QueryHistoryEntry {
  id: string;
  connectionId: string;
  database: string;
  container: string;
  query: string;
  queryHash?: string;
  executedAt: string;
  requestCharge?: number;
  durationMs?: number;
  resultCount?: number;
  roundTrips?: number;
  retrievedDocumentCount?: number;
  outputDocumentCount?: number;
  useCrossPartition?: boolean;
  partitionKeyValue?: string | null;
  success: boolean;
  error?: string;
}

export type SavedQueryScope = "connection" | "collection";

export interface SavedQuery {
  id: string;
  name: string;
  query: string;
  connection_id: string;
  database?: string;
  container?: string;
  created_at?: string;
}

export interface DocumentIdentifier {
  connection_id: string;
  database: string;
  container: string;
  document_id: string;
  partition_key_value: string;
}

export interface DecryptedDocumentPreview {
  document: Record<string, unknown>;
  decrypted_paths: string[];
  skipped_paths: string[];
}

export interface ContainerIdentifier {
  connection_id: string;
  database: string;
  container: string;
}

export interface ImportResult {
  imported_count: number;
  failed_count: number;
  errors: string[];
  request_charge: number;
  duration_ms: number;
  /** True when the user stopped the job: the counts cover only what was written. */
  aborted?: boolean;
  /** Set when recreating a container could not put every document back. */
  backup_path?: string;
}

/** How a container interprets spatial data: points on the earth, or a flat plane. */
export type GeospatialType = "geography" | "geometry";

export interface ContainerSettings {
  id: string;
  partition_key_paths: string[];
  /** Absent means time to live is off; -1 means on with no default expiry. */
  default_ttl?: number | null;
  client_encryption_policy?: ClientEncryptionPolicy | null;
  /** "Hash" for a single partition key, "MultiHash" when hierarchical. */
  partition_key_kind?: string | null;
  partition_key_version?: number | null;
  geospatial_type: GeospatialType;
}

export interface UpdateContainerSettingsRequest {
  connection_id: string;
  database: string;
  container: string;
  default_ttl?: number | null;
  geospatial_type: GeospatialType;
}

export interface IndexingPolicySnapshot {
  database: string;
  container: string;
  indexing_policy: Record<string, unknown>;
  etag?: string | null;
}

export interface ApplyIndexingPolicyRequest {
  connection_id: string;
  database: string;
  container: string;
  indexing_policy: Record<string, unknown>;
}

export interface RecreateContainerRequest {
  connection_id: string;
  database: string;
  container: string;
  restore_data: boolean;
}

export interface DuplicateContainerRequest {
  connection_id: string;
  database: string;
  source_container: string;
  target_container: string;
  copy_data: boolean;
}

export interface ExportToFileRequest {
  connection_id: string;
  database: string;
  container: string;
  file_path: string;
}

export interface ExportToFileResult {
  document_count: number;
  file_size_bytes: number;
  duration_ms: number;
}

export interface ImportFromFileRequest {
  connection_id: string;
  database: string;
  container: string;
  file_path: string;
  partition_key_path: string;
}

export interface CreateDatabaseRequest {
  connection_id: string;
  database: string;
  /** Shared throughput for every container in the database; omitted for per-container throughput. */
  throughput?: ThroughputConfig;
}

export type ThroughputConfig =
  | { type: "manual"; rus: number }
  | { type: "autoscale"; max_rus: number };

export interface ContainerConfigurationReview {
  id: string;
  partition_key_paths: string[];
  default_ttl?: number | null;
  throughput?: ThroughputConfig | null;
  throughput_source: ContainerThroughputSource;
  indexing_mode?: string | null;
  automatic_indexing?: boolean | null;
  included_path_count: number;
  excluded_path_count: number;
  unique_key_count: number;
  client_encryption_policy?: ClientEncryptionPolicy | null;
}

export interface DatabaseConfigurationReview {
  id: string;
  throughput?: ThroughputConfig | null;
  container_count: number;
  shared_throughput_container_count: number;
  dedicated_throughput_container_count: number;
  containers: ContainerConfigurationReview[];
}

export interface UsageMetricsRequest {
  connection_id: string;
  database?: string | null;
  container?: string | null;
  timespan: string;
  interval: string;
  metrics: string[];
}

export interface UsageMetricPoint {
  timestamp: string;
  metric: string;
  unit?: string | null;
  total?: number | null;
  average?: number | null;
  maximum?: number | null;
  count?: number | null;
  database?: string | null;
  container?: string | null;
  operation?: string | null;
  status_code?: string | null;
  region?: string | null;
}

export interface UsageMetricsResponse {
  resource: CosmosAzureResource;
  timespan: string;
  interval: string;
  points: UsageMetricPoint[];
  /** Anything Azure Monitor would not answer, so a chart of zero can explain itself. */
  notes?: string[];
}

export interface AccountDashboardRequest {
  connection_id: string;
  timespan: string;
  interval: string;
}

export type DashboardUnit = "count" | "bytes" | "percent" | "milliseconds";
export type DashboardAggregation = "total" | "average" | "maximum";

export interface DashboardPoint {
  timestamp: string;
  value: number;
}

export interface DashboardSeries {
  label: string;
  points: DashboardPoint[];
  /** Window total for a counter, latest bucket for a gauge, peak for a maximum. */
  headline: number;
  peak: number;
  total: number;
}

export interface DashboardPanel {
  id: string;
  title: string;
  subtitle: string;
  unit: DashboardUnit;
  aggregation: DashboardAggregation;
  /** The bucket actually used, which can be coarser than the one requested. */
  interval: string;
  series: DashboardSeries[];
  series_truncated: number;
}

export interface AccountDashboard {
  account_name: string;
  timespan: string;
  interval: string;
  panels: DashboardPanel[];
  /** Panels that could not be read, so a missing one is visibly missing. */
  degraded: string[];
}

export interface ClusterLoadRequest {
  connection_id: string;
  database: string;
  container?: string | null;
  timespan: string;
  interval: string;
}

export type LoadSeverity = "critical" | "warning" | "info";

/** Which existing screen resolves a finding. The advisor never acts by itself. */
export type LoadAction = "throughput" | "indexing_policy" | "partition_key" | "queries";

export interface LoadEvidence {
  label: string;
  value: string;
}

export interface LoadFinding {
  code: string;
  severity: LoadSeverity;
  title: string;
  detail: string;
  recommendation: string;
  evidence: LoadEvidence[];
  action?: LoadAction | null;
}

export interface OperationShare {
  operation: string;
  requests: number;
  share: number;
}

export interface LoadSummary {
  sample_count: number;
  interval_seconds: number;
  total_request_units: number;
  peak_ru_per_second?: number | null;
  avg_ru_per_second?: number | null;
  total_requests: number;
  throttled_requests: number;
  /** Null means the status-code split was unavailable, not that nothing was throttled. */
  throttle_rate?: number | null;
  peak_normalized_ru?: number | null;
  avg_normalized_ru?: number | null;
  data_bytes?: number | null;
  index_bytes?: number | null;
  throughput?: ThroughputConfig | null;
  provisioned_ru?: number | null;
  operation_mix: OperationShare[];
  write_share?: number | null;
}

export interface LoadReport {
  timespan: string;
  interval: string;
  scope: string;
  summary: LoadSummary;
  findings: LoadFinding[];
  /** Metrics the advisor wanted but could not read, so gaps are not read as health. */
  degraded: string[];
}

export interface CreateContainerRequest {
  connection_id: string;
  database: string;
  container: string;
  partition_key_paths: string[];
  throughput?: ThroughputConfig;
}

export interface QueryTab {
  id: string;
  title: string;
  connectionId: string;
  database: string;
  container: string;
  partitionKeyPaths: string[];
  clientEncryptionPolicy: ClientEncryptionPolicy | null;
  selectedPartitionKeyPath: string | null;
  useCrossPartition: boolean;
  query: string;
  partitionKeyValue: string;
  maxItems: number;
  result: QueryResult | null;
  isExecuting: boolean;
  error: string | null;
  selectedDocumentIndex: number | null;
  editedDocument: string | null;
  resultView: "table" | "json" | "document" | "explain" | "stats" | "insights";
}

export interface TreeNode {
  type: "connection" | "database" | "container";
  id: string;
  label: string;
  connectionId: string;
  database?: string;
  container?: string;
  partitionKeyPaths?: string[];
  children?: TreeNode[];
  isExpanded?: boolean;
  isLoading?: boolean;
}

// --- AI Query -------------------------------------------------------------

export type AiProviderKind = "azure_openai";

/** Which Azure OpenAI API requests go through. */
export type AzureOpenAiApi = "chat_completions" | "responses";

/** Saved AI Query settings as the backend exposes them: never the key itself. */
export interface AiSettingsInfo {
  provider: AiProviderKind;
  endpoint: string;
  deployment: string;
  api_version: string;
  api: AzureOpenAiApi;
  auth_mode: AuthMode;
  has_api_key: boolean;
}

export interface SaveAiSettingsRequest {
  provider: AiProviderKind;
  endpoint: string;
  deployment: string;
  api_version?: string | null;
  api: AzureOpenAiApi;
  auth_mode: AuthMode;
  /** A new key. Blank keeps the saved one. */
  api_key?: string | null;
}

export interface AiQueryRequest {
  connection_id: string;
  database: string;
  container: string;
  prompt: string;
  current_query?: string | null;
}

export type AiNoteSeverity = "good" | "info" | "warning";

export interface AiQueryNote {
  severity: AiNoteSeverity;
  code: string;
  message: string;
}

export interface AiQueryResult {
  query: string;
  explanation: string;
  /** Set when the query is limited to one partition key value. */
  partition_key_value: string | null;
  notes: AiQueryNote[];
  sampled_documents: number;
}
