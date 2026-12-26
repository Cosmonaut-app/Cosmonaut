import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { DEFAULT_THROUGHPUT_SELECTION, type ThroughputSelection } from "@/lib/throughput";
import { ThroughputSettings } from "./ThroughputSettings";

/** Drives the controlled component the way the dialog does. */
function Harness({ initial = DEFAULT_THROUGHPUT_SELECTION }: { initial?: ThroughputSelection }) {
  const [value, setValue] = useState(initial);
  return <ThroughputSettings value={value} onChange={setValue} label="Database throughput" />;
}

describe("ThroughputSettings", () => {
  it("defaults to autoscale and shows the derived minimum and cost range", () => {
    render(<Harness />);

    expect(screen.getByRole("radio", { name: "autoscale" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(screen.getByLabelText("Maximum RU/s")).toHaveValue(4000);
    expect(screen.getByLabelText("Minimum RU/s")).toHaveValue("400");
    expect(
      screen.getByText(/Estimated monthly cost \(USD\): \$35\.04 - \$350\.40/),
    ).toBeInTheDocument();
  });

  it("recomputes the minimum and the estimate as the maximum changes", async () => {
    const user = userEvent.setup();
    render(<Harness />);

    const maximum = screen.getByLabelText("Maximum RU/s");
    await user.clear(maximum);
    await user.type(maximum, "10000");

    expect(screen.getByLabelText("Minimum RU/s")).toHaveValue("1000");
    expect(screen.getByText(/\$87\.60 - \$876\.00/)).toBeInTheDocument();
  });

  it("switches to manual and quotes hourly, daily and monthly cost", async () => {
    const user = userEvent.setup();
    render(<Harness />);

    await user.click(screen.getByRole("radio", { name: "manual" }));

    expect(screen.getByLabelText("Required RU/s")).toHaveValue(400);
    expect(screen.queryByLabelText("Minimum RU/s")).not.toBeInTheDocument();
    expect(
      screen.getByText(/\$0\.032 hourly \/ \$0\.77 daily \/ \$23\.36 monthly/),
    ).toBeInTheDocument();
  });

  it("keeps each mode's value when toggling back and forth", async () => {
    const user = userEvent.setup();
    render(<Harness />);

    await user.click(screen.getByRole("radio", { name: "manual" }));
    const required = screen.getByLabelText("Required RU/s");
    await user.clear(required);
    await user.type(required, "1200");

    await user.click(screen.getByRole("radio", { name: "autoscale" }));
    expect(screen.getByLabelText("Maximum RU/s")).toHaveValue(4000);

    await user.click(screen.getByRole("radio", { name: "manual" }));
    expect(screen.getByLabelText("Required RU/s")).toHaveValue(1200);
  });

  it("replaces the estimate with an error for an off-grid value", async () => {
    const user = userEvent.setup();
    render(<Harness />);

    const maximum = screen.getByLabelText("Maximum RU/s");
    await user.clear(maximum);
    await user.type(maximum, "4500");

    expect(screen.getByRole("alert")).toHaveTextContent("multiple of 1,000");
    expect(screen.queryByText(/Estimated monthly cost/)).not.toBeInTheDocument();
    expect(maximum).toHaveAttribute("aria-invalid", "true");
  });

  it("reports a cleared field instead of silently reading it as zero", async () => {
    const user = userEvent.setup();
    render(<Harness />);

    await user.clear(screen.getByLabelText("Maximum RU/s"));

    expect(screen.getByRole("alert")).toHaveTextContent("whole number");
  });

  it("links out to the capacity calculator", () => {
    render(<Harness />);

    expect(
      screen.getByRole("link", { name: /Estimate your required RU\/s with capacity calculator/ }),
    ).toHaveAttribute("href", expect.stringContaining("capacitycalculator"));
  });
});
