import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { setThemeMock } from "@/test/setup";
import { AppearanceMenu } from "./AppearanceMenu";

describe("AppearanceMenu", () => {
  it("offers light, dark and system", async () => {
    render(<AppearanceMenu />);
    await userEvent.click(screen.getByRole("button", { name: /appearance/i }));

    expect(screen.getByRole("menuitemradio", { name: "Light" })).toBeInTheDocument();
    expect(screen.getByRole("menuitemradio", { name: "Dark" })).toBeInTheDocument();
    expect(screen.getByRole("menuitemradio", { name: "System" })).toBeInTheDocument();
  });

  it("sets the theme when an option is chosen", async () => {
    render(<AppearanceMenu />);
    await userEvent.click(screen.getByRole("button", { name: /appearance/i }));
    await userEvent.click(screen.getByRole("menuitemradio", { name: "Light" }));

    expect(setThemeMock).toHaveBeenCalledWith("light");
  });
});
