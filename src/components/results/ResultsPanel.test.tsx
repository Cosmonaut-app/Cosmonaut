import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { useQueryStore } from "@/stores/queryStore";
import { makeResult, makeTab, resetStores } from "@/test/factories";
import { resetInvoke } from "@/test/invoke";
import { ResultsPanel } from "./ResultsPanel";

function seedTab(overrides = {}) {
  const tab = makeTab(overrides);
  useQueryStore.setState({ tabs: [tab], activeTabId: tab.id });
  return tab;
}

const encryptedPath = (path: string) => ({
  path,
  client_encryption_key_id: "cek1",
  encryption_type: "Deterministic",
  encryption_algorithm: "AEAD_AES_256_CBC_HMAC_SHA256",
});

describe("ResultsPanel", () => {
  beforeEach(() => {
    resetInvoke();
    resetStores();
  });

  it("renders nothing when there is no active tab", () => {
    const { container } = render(<ResultsPanel />);

    expect(container).toBeEmptyDOMElement();
  });

  it("shows a progress state while the query runs", () => {
    seedTab({ isExecuting: true });
    render(<ResultsPanel />);

    expect(screen.getByText("Executing query…")).toBeInTheDocument();
  });

  it("prefers the error state over any stale result", () => {
    // A failed re-run must not leave the previous result on screen.
    seedTab({
      error: "Request rate is large",
      result: makeResult({ documents: [{ id: "a" }], count: 1 }),
    });
    render(<ResultsPanel />);

    expect(screen.getByText("Query failed")).toBeInTheDocument();
    expect(screen.getByText("Request rate is large")).toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: /table/i })).not.toBeInTheDocument();
  });

  it("prompts to run a query before any result exists", () => {
    seedTab();
    render(<ResultsPanel />);

    expect(screen.getByText("Run a query to see results")).toBeInTheDocument();
  });

  it("summarises row count, charge, duration and throughput", () => {
    seedTab({
      result: makeResult({
        documents: [{ id: "a" }],
        count: 1,
        request_charge: 3.456,
        duration_ms: 87,
        ru_per_sec: 39.71,
      }),
    });
    render(<ResultsPanel />);

    expect(screen.getByTitle("rows")).toHaveTextContent("1");
    // Charge and throughput are rounded for display.
    expect(screen.getByTitle("request units")).toHaveTextContent("3.46 RU");
    expect(screen.getByTitle("duration")).toHaveTextContent("87ms");
    expect(screen.getByTitle("throughput")).toHaveTextContent("39.7 RU/s");
  });

  it("offers the Document tab only once a row is selected", async () => {
    const tab = seedTab({ result: makeResult({ documents: [{ id: "a" }], count: 1 }) });
    render(<ResultsPanel />);

    expect(screen.queryByRole("tab", { name: /document/i })).not.toBeInTheDocument();

    useQueryStore.getState().updateTab(tab.id, { selectedDocumentIndex: 0 });

    expect(await screen.findByRole("tab", { name: /document/i })).toBeInTheDocument();
  });

  it("records the chosen view on the tab", async () => {
    const tab = seedTab({ result: makeResult({ documents: [{ id: "a" }], count: 1 }) });
    render(<ResultsPanel />);

    await userEvent.click(screen.getByRole("tab", { name: /stats/i }));

    expect(useQueryStore.getState().tabs.find((t) => t.id === tab.id)?.resultView).toBe("stats");
  });

  it("announces encrypted paths declared by the container", () => {
    seedTab({
      result: makeResult({ documents: [{ id: "a" }], count: 1 }),
      clientEncryptionPolicy: {
        included_paths: [encryptedPath("/ssn"), encryptedPath("/dob")],
        policy_format_version: 2,
      },
    });
    render(<ResultsPanel />);

    expect(screen.getByText("Always Encrypted")).toBeInTheDocument();
    expect(screen.getByText("/ssn")).toBeInTheDocument();
    expect(screen.getByText("/dob")).toBeInTheDocument();
  });

  it("collapses the encrypted path list beyond four entries", () => {
    seedTab({
      result: makeResult({ documents: [{ id: "a" }], count: 1 }),
      clientEncryptionPolicy: {
        included_paths: ["/a", "/b", "/c", "/d", "/e", "/f"].map(encryptedPath),
        policy_format_version: 2,
      },
    });
    render(<ResultsPanel />);

    expect(screen.getByText("/d")).toBeInTheDocument();
    expect(screen.queryByText("/e")).not.toBeInTheDocument();
    expect(screen.getByText("+2 more")).toBeInTheDocument();
  });

  it("omits the encryption banner for an unencrypted container", () => {
    seedTab({ result: makeResult({ documents: [{ id: "a" }], count: 1 }) });
    render(<ResultsPanel />);

    expect(screen.queryByText("Always Encrypted")).not.toBeInTheDocument();
  });
});
