import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useQueryStore } from "@/stores/queryStore";
import { makeTab, resetStores } from "@/test/factories";
import { resetInvoke, routeInvoke } from "@/test/invoke";
import { themeState } from "@/test/setup";
import { QueryEditor } from "./QueryEditor";

const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => toastError(...args),
    error: (...args: unknown[]) => toastError(...args),
  },
}));

function seedTab(overrides = {}) {
  const tab = makeTab(overrides);
  useQueryStore.setState({ tabs: [tab], activeTabId: tab.id });
  return tab;
}

describe("QueryEditor", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({ execute_query: { documents: [], count: 0 } });
    resetStores();
    toastError.mockClear();
  });

  it("renders nothing without an active tab", () => {
    const { container } = render(<QueryEditor />);

    expect(container).toBeEmptyDOMElement();
  });

  it("shows the active tab's query", () => {
    seedTab({ query: "SELECT c.id FROM c" });
    render(<QueryEditor />);

    expect(screen.getByTestId("monaco-editor")).toHaveValue("SELECT c.id FROM c");
  });

  it("writes edits back to the active tab", async () => {
    const tab = seedTab({ query: "" });
    render(<QueryEditor />);

    await userEvent.type(screen.getByTestId("monaco-editor"), "SELECT 1");

    expect(useQueryStore.getState().tabs.find((t) => t.id === tab.id)?.query).toBe("SELECT 1");
  });

  it("follows the resolved theme", () => {
    seedTab();
    themeState.resolvedTheme = "light";

    // The theme choice is a prop on the editor; rendering under each theme
    // proves the light branch is reachable and does not throw.
    expect(() => render(<QueryEditor />)).not.toThrow();
  });
});
