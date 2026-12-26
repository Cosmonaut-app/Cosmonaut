import { invoke } from "@tauri-apps/api/core";
import type {
  AccountDashboard,
  AccountDashboardRequest,
  AiQueryRequest,
  AiQueryResult,
  AiSettingsInfo,
  ApplyIndexingPolicyRequest,
  AuthMode,
  AzureCliCosmosAccount,
  ClusterLoadRequest,
  ConnectionDecryptionProfile,
  ConnectionInfo,
  ContainerIdentifier,
  ContainerInfo,
  ContainerSettings,
  CreateContainerRequest,
  CreateDatabaseRequest,
  DatabaseConfigurationReview,
  DatabaseInfo,
  DecryptedDocumentPreview,
  DocumentIdentifier,
  DuplicateContainerRequest,
  ExportToFileRequest,
  ExportToFileResult,
  ImportFromFileRequest,
  ImportResult,
  IndexingPolicySnapshot,
  LoadReport,
  QueryRequest,
  QueryResult,
  RecreateContainerRequest,
  SaveAiSettingsRequest,
  SavedQuery,
  UpdateContainerSettingsRequest,
  UsageMetricsRequest,
  UsageMetricsResponse,
} from "./types";

export async function listConnections(): Promise<ConnectionInfo[]> {
  return invoke("list_connections");
}

export async function listCosmosAccountsViaAzureCli(): Promise<AzureCliCosmosAccount[]> {
  return invoke("list_cosmos_accounts_via_azure_cli");
}

export async function saveConnection(
  name: string,
  endpoint: string,
  key: string,
  authMode?: AuthMode,
  decryptionProfile?: ConnectionDecryptionProfile | null,
  id?: string,
): Promise<ConnectionInfo> {
  return invoke("save_connection", {
    name,
    endpoint,
    key,
    authMode,
    decryptionProfile,
    id,
  });
}

export async function saveConnectionViaAzureCli(params: {
  name: string;
  endpoint: string;
  resourceGroup: string;
  accountName: string;
  subscriptionId?: string;
  useSecondaryKey?: boolean;
  authMode?: AuthMode;
  decryptionProfile?: ConnectionDecryptionProfile | null;
  id?: string;
}): Promise<ConnectionInfo> {
  return invoke("save_connection_via_azure_cli", params);
}

/**
 * Adds the built-in read-only sample connection.
 *
 * Idempotent (fixed id) and served from the in-app dataset, so a first-time user
 * with no Azure account can explore a populated workspace.
 */
export async function addSampleConnection(): Promise<ConnectionInfo> {
  return invoke("add_sample_connection");
}

export async function deleteConnection(id: string): Promise<void> {
  return invoke("delete_connection", { id });
}

export async function testConnection(id: string): Promise<boolean> {
  return invoke("test_connection", { id });
}

export async function listDatabases(connectionId: string): Promise<DatabaseInfo[]> {
  return invoke("list_databases", { connectionId });
}

export async function listContainers(
  connectionId: string,
  database: string,
): Promise<ContainerInfo[]> {
  return invoke("list_containers", { connectionId, database });
}

export async function reviewDatabaseConfiguration(
  connectionId: string,
  database: string,
): Promise<DatabaseConfigurationReview> {
  return invoke("review_database_configuration", { connectionId, database });
}

export async function getUsageMetrics(request: UsageMetricsRequest): Promise<UsageMetricsResponse> {
  return invoke("get_usage_metrics", { request });
}

export async function getAccountDashboard(
  request: AccountDashboardRequest,
): Promise<AccountDashboard> {
  return invoke("get_account_dashboard", { request });
}

export async function analyzeClusterLoad(request: ClusterLoadRequest): Promise<LoadReport> {
  return invoke("analyze_cluster_load", { request });
}

export async function executeQuery(request: QueryRequest): Promise<QueryResult> {
  return invoke("execute_query", { request });
}

export async function listSavedQueries(connectionId: string): Promise<SavedQuery[]> {
  return invoke("list_saved_queries", { connectionId });
}

export async function saveSavedQuery(request: {
  id?: string;
  name: string;
  query: string;
  connection_id: string;
  database?: string;
  container?: string;
}): Promise<SavedQuery> {
  return invoke("save_saved_query", { request });
}

export async function deleteSavedQuery(id: string): Promise<void> {
  return invoke("delete_saved_query", { id });
}

export async function getDecryptedDocumentPreview(
  ident: DocumentIdentifier,
): Promise<DecryptedDocumentPreview> {
  return invoke("get_decrypted_document_preview", { ident });
}

export async function saveDocument(
  connectionId: string,
  database: string,
  container: string,
  document: Record<string, unknown>,
  partitionKeyValue: string,
): Promise<Record<string, unknown>> {
  return invoke("save_document", {
    connectionId,
    database,
    container,
    document,
    partitionKeyValue,
  });
}

export async function updateDocument(
  connectionId: string,
  database: string,
  container: string,
  document: Record<string, unknown>,
  partitionKeyValue: string,
): Promise<Record<string, unknown>> {
  return invoke("update_document", {
    connectionId,
    database,
    container,
    document,
    partitionKeyValue,
  });
}

export async function deleteDocument(ident: DocumentIdentifier): Promise<void> {
  return invoke("delete_document", { ident });
}

export async function getContainerSettings(ident: ContainerIdentifier): Promise<ContainerSettings> {
  return invoke("get_container_settings", { ident });
}

export async function updateContainerSettings(
  request: UpdateContainerSettingsRequest,
): Promise<ContainerSettings> {
  return invoke("update_container_settings", { request });
}

export async function getContainerIndexingPolicy(
  ident: ContainerIdentifier,
): Promise<IndexingPolicySnapshot> {
  return invoke("get_container_indexing_policy", { ident });
}

export async function applyContainerIndexingPolicy(
  request: ApplyIndexingPolicyRequest,
): Promise<IndexingPolicySnapshot> {
  return invoke("apply_container_indexing_policy", { request });
}

export async function recreateContainer(request: RecreateContainerRequest): Promise<ImportResult> {
  return invoke("recreate_container", { request });
}

export async function duplicateContainer(
  request: DuplicateContainerRequest,
): Promise<ImportResult> {
  return invoke("duplicate_container", { request });
}

export async function exportContainerToFile(
  request: ExportToFileRequest,
): Promise<ExportToFileResult> {
  return invoke("export_container_to_file", { request });
}

export async function importFromFile(request: ImportFromFileRequest): Promise<ImportResult> {
  return invoke("import_from_file", { request });
}

/**
 * Ask the import currently writing to a container to stop.
 *
 * Cancellation is cooperative and lands on a document boundary, so documents
 * already written stay written. Resolves false when no job was running.
 */
export async function cancelContainerJob(ident: ContainerIdentifier): Promise<boolean> {
  return invoke("cancel_container_job", { ident });
}

export async function createDatabase(request: CreateDatabaseRequest): Promise<DatabaseInfo> {
  return invoke("create_database", { request });
}

export async function createContainer(request: CreateContainerRequest): Promise<ContainerInfo> {
  return invoke("create_container", { request });
}

export async function deleteDatabaseResource(
  connectionId: string,
  database: string,
): Promise<void> {
  return invoke("delete_database_resource", { connectionId, database });
}

export async function deleteContainerResource(ident: ContainerIdentifier): Promise<void> {
  return invoke("delete_container_resource", { ident });
}

export async function getAiSettings(): Promise<AiSettingsInfo | null> {
  return invoke("get_ai_settings");
}

export async function saveAiSettings(request: SaveAiSettingsRequest): Promise<AiSettingsInfo> {
  return invoke("save_ai_settings", { request });
}

export async function deleteAiSettings(): Promise<void> {
  return invoke("delete_ai_settings");
}

/** Asks the configured AI provider for a query that answers `request.prompt`. */
export async function generateAiQuery(request: AiQueryRequest): Promise<AiQueryResult> {
  return invoke("generate_ai_query", { request });
}
