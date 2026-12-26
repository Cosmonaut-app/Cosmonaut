import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ContainerActionMenu } from "./ContainerActionMenu";

describe("ContainerActionMenu", () => {
  it("offers every container action", () => {
    render(<ContainerActionMenu onSelect={vi.fn()} />);

    expect(screen.getByText("Export Container")).toBeInTheDocument();
    expect(screen.getByText("Import Documents")).toBeInTheDocument();
    expect(screen.getByText("Duplicate Container")).toBeInTheDocument();
    expect(screen.getByText("Recreate Container")).toBeInTheDocument();
  });

  it("reports the chosen action", async () => {
    const onSelect = vi.fn();
    render(<ContainerActionMenu onSelect={onSelect} />);

    await userEvent.click(screen.getByText("Export Container"));
    expect(onSelect).toHaveBeenCalledWith("export");

    await userEvent.click(screen.getByText("Recreate Container"));
    expect(onSelect).toHaveBeenCalledWith("recreate");
  });

  it("describes what each action does", () => {
    render(<ContainerActionMenu onSelect={vi.fn()} />);
    expect(screen.getByText("Download all documents as JSON file")).toBeInTheDocument();
    expect(screen.getByText("Delete and recreate with same settings")).toBeInTheDocument();
  });
});
