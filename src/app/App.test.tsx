import { render, screen, fireEvent } from "@testing-library/react";
import { describe, expect, it, beforeEach } from "vitest";
import { App } from "./App";
import { useUiStore } from "../stores/useUiStore";

describe("ApiOTeam Desktop Shell", () => {
  beforeEach(() => {
    useUiStore.setState({
      appInfo: null,
      tree: { projects: [] },
      theme: "light",
      sidebarCollapsed: false,
      historyCollapsed: false,
      expandedProjects: {},
      expandedCollections: {},
      selectedProjectId: null,
      selectedCollectionId: null,
      selectedRequestId: null,
      openTabs: [],
      activeDocument: null,
      statusMessage: null,
    });
  });

  it("renders the three primary desktop regions and top toolbar", () => {
    render(<App />);
    expect(screen.getByLabelText("Top toolbar")).toBeInTheDocument();
    expect(screen.getByLabelText("Project tree")).toBeInTheDocument();
    expect(screen.getByLabelText("Request workspace")).toBeInTheDocument();
    expect(screen.getByLabelText("Response history")).toBeInTheDocument();
    expect(screen.getByLabelText("Status bar")).toBeInTheDocument();
  });

  it("toggles Light/Dark theme class on document root", () => {
    render(<App />);
    expect(document.documentElement.classList.contains("dark")).toBe(false);

    fireEvent.click(screen.getByLabelText("Toggle theme"));
    expect(document.documentElement.classList.contains("dark")).toBe(true);
  });

  it("collapses and expands the left sidebar", () => {
    render(<App />);
    expect(screen.getByLabelText("Project tree")).toBeInTheDocument();

    fireEvent.click(screen.getByTitle("Hide project tree"));
    expect(screen.queryByLabelText("Project tree")).not.toBeInTheDocument();

    fireEvent.click(screen.getByTitle("Show project tree"));
    expect(screen.getByLabelText("Project tree")).toBeInTheDocument();
  });
});
