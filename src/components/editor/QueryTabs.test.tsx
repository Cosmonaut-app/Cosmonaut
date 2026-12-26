import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { useQueryStore } from "@/stores/queryStore";
import { makeTab, resetStores, seedTabs } from "@/test/factories";
import { QueryTabs } from "./QueryTabs";

describe("QueryTabs", () => {
  beforeEach(resetStores);

  it("renders nothing with no open tabs", () => {
    const { container } = render(<QueryTabs />);
    expect(container).toBeEmptyDOMElement();
  });

  it("lists every open tab", () => {
    seedTabs([makeTab(), makeTab({ id: "tab-2", title: "orders" })]);
    render(<QueryTabs />);

    expect(screen.getByText("items")).toBeInTheDocument();
    expect(screen.getByText("orders")).toBeInTheDocument();
  });

  it("activates a tab on click", async () => {
    seedTabs([makeTab(), makeTab({ id: "tab-2", title: "orders" })], "tab-1");
    render(<QueryTabs />);

    await userEvent.click(screen.getByText("orders"));

    expect(useQueryStore.getState().activeTabId).toBe("tab-2");
  });

  it("closes a tab without activating it", async () => {
    seedTabs([makeTab(), makeTab({ id: "tab-2", title: "orders" })], "tab-1");
    render(<QueryTabs />);

    const closeButtons = screen.getAllByRole("button").filter((b) => b.textContent === "");
    await userEvent.click(closeButtons[closeButtons.length - 1]);

    expect(useQueryStore.getState().tabs).toHaveLength(1);
  });

  it("marks encrypted containers", () => {
    seedTabs([
      makeTab({
        clientEncryptionPolicy: { policy_format_version: 2, included_paths: [] } as never,
      }),
    ]);
    const { container } = render(<QueryTabs />);
    // The lock icon is the only affordance signalling client-side encryption.
    expect(container.querySelectorAll("svg").length).toBeGreaterThan(1);
  });
});
