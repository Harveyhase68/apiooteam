import { describe, expect, it } from "vitest";
import { extractVariableNames } from "./VariablePopover";

describe("extractVariableNames", () => {
  it("extracts unique {{variable}} names and skips escaped sequences", () => {
    const url =
      "https://{{base_url}}/api/{{ version }}/users/{{base_url}}?lit=\\{{ignored}}";
    expect(extractVariableNames(url)).toEqual(["base_url", "version"]);
  });

  it("returns empty array when no variables exist", () => {
    expect(extractVariableNames("https://example.com/health")).toEqual([]);
  });
});
