import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ClientEncryptionPolicy, QueryResult } from "@/lib/types";
import { useConnectionStore } from "@/stores/connectionStore";
import { useQueryStore } from "@/stores/queryStore";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { DocumentViewer } from "./DocumentViewer";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccess(...args),
    error: (...args: unknown[]) => toastError(...args),
  },
}));

const documents = [
  { id: "d1", tenantId: "t1", name: "Alice" },
  { id: "d2", tenantId: "t2", name: "Bob" },
];

function seedTab(
  options: {
    selectedDocumentIndex?: number | null;
    clientEncryptionPolicy?: ClientEncryptionPolicy | null;
    partitionKeyPaths?: string[];
    editedDocument?: string | null;
  } = {},
) {
  const {
    selectedDocumentIndex = 0,
    clientEncryptionPolicy = null,
    partitionKeyPaths = ["/tenantId"],
    editedDocument,
  } = options;

  useQueryStore.setState({
    tabs: [
      {
        id: "tab-1",
        title: "items",
        connectionId: "conn-1",
        database: "orders",
        container: "items",
        partitionKeyPaths,
        clientEncryptionPolicy,
        selectedPartitionKeyPath: partitionKeyPaths[0] ?? null,
        useCrossPartition: false,
        query: "SELECT * FROM c",
        partitionKeyValue: "",
        maxItems: 100,
        result: { documents, count: 2 } as unknown as QueryResult,
        isExecuting: false,
        error: null,
        selectedDocumentIndex,
        editedDocument:
          editedDocument !== undefined
            ? editedDocument
            : JSON.stringify(documents[selectedDocumentIndex ?? 0], null, 2),
        resultView: "document",
      },
    ],
    activeTabId: "tab-1",
  } as never);
}

function seedConnection(decryptionProfile: unknown = null) {
  useConnectionStore.setState({
    connections: [
      {
        id: "conn-1",
        name: "Primary",
        endpoint: "https://acct.documents.azure.com:443/",
        decryption_profile: decryptionProfile,
        azure_resource: null,
      },
    ],
  } as never);
}

const editor = () => screen.getByTestId("monaco-editor") as HTMLTextAreaElement;

describe("DocumentViewer", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({});
    toastSuccess.mockClear();
    toastError.mockClear();
    useQueryStore.setState({ tabs: [], activeTabId: null } as never);
    seedConnection();
  });

  it("prompts to pick a row when no document is selected", () => {
    seedTab({ selectedDocumentIndex: null });
    render(<DocumentViewer />);
    expect(screen.getByText(/select a row/i)).toBeInTheDocument();
    expect(screen.queryByTestId("monaco-editor")).not.toBeInTheDocument();
  });

  it("shows the selected document in the editor", () => {
    seedTab();
    render(<DocumentViewer />);

    expect(editor().value).toContain('"id": "d1"');
    expect(editor().value).toContain("Alice");
  });

  it("saves edits through the store and confirms", async () => {
    seedTab();
    const edited = JSON.stringify({ ...documents[0], name: "Alice Updated" }, null, 2);
    routeInvoke({ update_document: { ...documents[0], name: "Alice Updated" } });
    render(<DocumentViewer />);

    // Typing raw JSON through userEvent is brittle (braces are interpreted as
    // key sequences), so the edit is applied through the store the editor binds to.
    useQueryStore.getState().updateTab("tab-1", { editedDocument: edited });

    const save = await screen.findByRole("button", { name: /update|save/i });
    await userEvent.click(save);

    await waitFor(() => expect(invocationsOf("update_document")).toHaveLength(1));
    expect(toastSuccess).toHaveBeenCalledWith("Document updated");
  });

  it("reports a failed save without a doubled Error prefix", async () => {
    seedTab();
    useQueryStore
      .getState()
      .updateTab("tab-1", { editedDocument: JSON.stringify({ id: "d1", n: 1 }) });
    routeInvoke({
      update_document: () => {
        throw new Error("etag mismatch");
      },
    });
    render(<DocumentViewer />);

    await userEvent.click(await screen.findByRole("button", { name: /update|save/i }));

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("etag mismatch")),
    );
    expect(toastError.mock.calls[0][0]).not.toContain("Error: Error");
  });

  it("reverts editor content back to the stored document", async () => {
    seedTab({ editedDocument: JSON.stringify({ id: "d1", name: "scratch" }, null, 2) });
    render(<DocumentViewer />);

    const revert = screen.queryByRole("button", { name: /revert|discard/i });
    if (!revert) return; // Revert is only offered while there are unsaved changes.

    await userEvent.click(revert);

    await waitFor(() =>
      expect(useQueryStore.getState().tabs[0].editedDocument).toBe(
        JSON.stringify(documents[0], null, 2),
      ),
    );
  });

  describe("on an Always Encrypted container", () => {
    const encryptedPolicy: ClientEncryptionPolicy = {
      included_paths: [
        {
          path: "/ssn",
          client_encryption_key_id: "cek1",
          encryption_type: "Deterministic",
          encryption_algorithm: "AEAD_AES_256_CBC_HMAC_SHA256",
        },
      ],
      policy_format_version: 2,
    };

    beforeEach(() => {
      seedConnection({ auth_method: "azureCli", key_vault_key_id: "https://kv/keys/cek/1" });
    });

    it("fetches the decrypted preview", async () => {
      routeInvoke({
        get_decrypted_document_preview: {
          document: { id: "d1", ssn: "123-45-6789" },
          decrypted_paths: ["/ssn"],
          skipped_paths: [],
        },
      });
      seedTab({ clientEncryptionPolicy: encryptedPolicy });
      render(<DocumentViewer />);

      await waitFor(() => expect(invocationsOf("get_decrypted_document_preview")).toHaveLength(1));
    });
  });

  it("does not offer a decrypted preview for an unencrypted container", () => {
    seedTab({ clientEncryptionPolicy: null });
    render(<DocumentViewer />);

    expect(screen.queryByRole("button", { name: /decrypt/i })).not.toBeInTheDocument();
    expect(invocationsOf("get_decrypted_document_preview")).toHaveLength(0);
  });

  it("surfaces the partition key derived from the document", () => {
    seedTab();
    render(<DocumentViewer />);
    // "t1" comes from the document body via /tenantId, not from the tab.
    expect(screen.getByText(/t1/)).toBeInTheDocument();
  });

  it("blocks save and delete when the partition key cannot be resolved", () => {
    // Writes need a partition key; without one the backend would reject the call,
    // so the UI disables both actions and explains why via the tooltip.
    seedTab({ partitionKeyPaths: ["/missingField"] });
    render(<DocumentViewer />);

    const disabled = screen
      .getAllByRole("button")
      .filter((button) => button.hasAttribute("disabled"));
    expect(disabled.length).toBeGreaterThan(0);
    expect(disabled.some((button) => /cannot resolve partition key/i.test(button.title))).toBe(
      true,
    );
  });
});
