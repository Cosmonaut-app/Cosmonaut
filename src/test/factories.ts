import type { ConnectionInfo, QueryResult, QueryTab } from "@/lib/types";
import { useConnectionStore } from "@/stores/connectionStore";
import { useQueryStore } from "@/stores/queryStore";

/** Shared fixtures so component tests describe intent instead of restating shapes. */

export function makeConnection(overrides: Partial<ConnectionInfo> = {}): ConnectionInfo {
  return {
    id: "conn-1",
    name: "Primary",
    endpoint: "https://acct.documents.azure.com:443/",
    auth_mode: "key",
    decryption_profile: null,
    azure_resource: null,
    ...overrides,
  } as ConnectionInfo;
}

export function makeResult(overrides: Partial<QueryResult> = {}): QueryResult {
  return {
    documents: [],
    count: 0,
    request_charge: 2.5,
    duration_ms: 120,
    ru_per_sec: 20,
    query_stats: null,
    ...overrides,
  } as QueryResult;
}

export function makeTab(overrides: Partial<QueryTab> = {}): QueryTab {
  return {
    id: "tab-1",
    title: "items",
    connectionId: "conn-1",
    database: "orders",
    container: "items",
    partitionKeyPaths: ["/tenantId"],
    clientEncryptionPolicy: null,
    selectedPartitionKeyPath: "/tenantId",
    useCrossPartition: false,
    query: "SELECT * FROM c",
    partitionKeyValue: "",
    maxItems: 100,
    result: null,
    isExecuting: false,
    error: null,
    selectedDocumentIndex: null,
    editedDocument: null,
    resultView: "table",
    ...overrides,
  } as QueryTab;
}

/** Resets every store to empty; call from beforeEach so tests cannot leak state. */
export function resetStores(): void {
  useConnectionStore.setState({
    connections: [],
    activeConnectionId: null,
    isLoading: false,
    showManager: false,
    editingConnection: null,
  } as never);
  useQueryStore.setState({
    tabs: [],
    activeTabId: null,
    savedQueries: [],
    queryHistory: [],
    favoriteQueryKeys: [],
  } as never);
}

export function seedTabs(tabs: QueryTab[], activeTabId?: string | null): void {
  useQueryStore.setState({
    tabs,
    activeTabId: activeTabId !== undefined ? activeTabId : (tabs[0]?.id ?? null),
  } as never);
}

export function seedConnections(
  connections: ConnectionInfo[],
  activeConnectionId: string | null = null,
): void {
  useConnectionStore.setState({ connections, activeConnectionId } as never);
}
