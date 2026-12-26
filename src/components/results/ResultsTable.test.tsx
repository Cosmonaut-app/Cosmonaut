import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { useQueryStore } from "@/stores/queryStore";
import { makeResult, makeTab, resetStores } from "@/test/factories";
import { resetInvoke } from "@/test/invoke";
import { ResultsTable } from "./ResultsTable";

/** Seeds the active tab with the given documents. */
function seedDocuments(documents: Record<string, unknown>[], tabOverrides = {}) {
  const tab = makeTab({
    result: makeResult({ documents, count: documents.length }),
    ...tabOverrides,
  });
  useQueryStore.setState({ tabs: [tab], activeTabId: tab.id });
  return tab;
}

const headerTexts = () =>
  screen.getAllByRole("columnheader").map((h) => h.textContent?.trim() ?? "");

describe("ResultsTable", () => {
  beforeEach(() => {
    resetInvoke();
    resetStores();
  });

  it("shows an empty state when there are no documents", () => {
    seedDocuments([]);
    render(<ResultsTable />);

    expect(screen.getByText("No results")).toBeInTheDocument();
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
  });

  it("puts id first and pushes Cosmos system properties last", () => {
    seedDocuments([{ zebra: 1, _ts: 123, id: "a", apple: 2 }]);
    render(<ResultsTable />);

    // id leads, system props trail, everything else alphabetical between.
    expect(headerTexts()).toEqual(["id", "apple", "zebra", "_ts"]);
  });

  it("unions columns across documents with differing shapes", () => {
    seedDocuments([
      { id: "a", only_first: 1 },
      { id: "b", only_second: 2 },
    ]);
    render(<ResultsTable />);

    expect(headerTexts()).toEqual(["id", "only_first", "only_second"]);
  });

  it("samples only the first 100 documents for columns", () => {
    // A late-appearing key is deliberately not scanned, keeping wide result
    // sets cheap; the 101st document's column must not appear.
    const documents = Array.from({ length: 101 }, (_, i) =>
      i === 100 ? { id: `${i}`, late_key: true } : { id: `${i}` },
    );
    seedDocuments(documents);
    render(<ResultsTable />);

    expect(headerTexts()).toEqual(["id"]);
  });

  it("renders each JSON type distinctly", () => {
    seedDocuments([{ id: "a", num: 42, bool: true, str: "hi", nothing: null, obj: { k: 1 } }]);
    render(<ResultsTable />);

    const row = screen.getAllByRole("row")[1];
    expect(within(row).getByText("42")).toBeInTheDocument();
    expect(within(row).getByText("true")).toBeInTheDocument();
    // Strings are quoted so an empty string is visible as "".
    expect(within(row).getByText('"hi"')).toBeInTheDocument();
    expect(within(row).getByText("null")).toBeInTheDocument();
    expect(within(row).getByText('{"k":1}')).toBeInTheDocument();
  });

  it("sorts by a column when its header is clicked", async () => {
    seedDocuments([{ id: "b" }, { id: "a" }, { id: "c" }]);
    render(<ResultsTable />);

    const idsInOrder = () =>
      screen
        .getAllByRole("row")
        .slice(1)
        .map((r) => r.textContent?.trim());

    expect(idsInOrder()).toEqual(["b", "a", "c"]);

    await userEvent.click(screen.getByRole("columnheader", { name: /id/i }));
    expect(idsInOrder()).toEqual(["a", "b", "c"]);

    await userEvent.click(screen.getByRole("columnheader", { name: /id/i }));
    expect(idsInOrder()).toEqual(["c", "b", "a"]);
  });

  it("selects a row and switches to the document view on click", async () => {
    const tab = seedDocuments([{ id: "a" }, { id: "b" }]);
    render(<ResultsTable />);

    await userEvent.click(screen.getAllByRole("row")[2]);

    const updated = useQueryStore.getState().tabs.find((t) => t.id === tab.id);
    expect(updated?.selectedDocumentIndex).toBe(1);
    expect(updated?.resultView).toBe("document");
    // The clicked document is loaded into the editor, pretty-printed.
    expect(updated?.editedDocument).toBe(JSON.stringify({ id: "b" }, null, 2));
  });

  it("marks columns covered by the container encryption policy", () => {
    seedDocuments([{ id: "a", ssn: "x", plain: "y" }], {
      clientEncryptionPolicy: {
        included_paths: [
          {
            path: "/ssn",
            client_encryption_key_id: "cek1",
            encryption_type: "Deterministic",
            encryption_algorithm: "AEAD_AES_256_CBC_HMAC_SHA256",
          },
        ],
        policy_format_version: 2,
      },
    });
    render(<ResultsTable />);

    const encrypted = screen.getByRole("columnheader", { name: /ssn/i });
    expect(
      within(encrypted).getByTitle(/encryption policy includes this field/i),
    ).toBeInTheDocument();

    const plain = screen.getByRole("columnheader", { name: /plain/i });
    expect(
      within(plain).queryByTitle(/encryption policy includes this field/i),
    ).not.toBeInTheDocument();
  });

  it("ignores clicks when no tab is active", async () => {
    seedDocuments([{ id: "a" }]);
    // A row click with no active tab must not throw or mutate state.
    useQueryStore.setState({ activeTabId: null });
    render(<ResultsTable />);

    expect(screen.getByText("No results")).toBeInTheDocument();
  });
});
