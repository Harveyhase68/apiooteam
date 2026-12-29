import { render, screen, fireEvent } from "@testing-library/react";
import { describe, expect, it, beforeEach } from "vitest";
import { App } from "./App";
import { DEFAULT_SHORTCUTS } from "../ipc/types";
import { useUiStore } from "../stores/useUiStore";

describe("ApiOTeam Phase 2 Desktop Shell & Project Management", () => {
  beforeEach(() => {
    useUiStore.setState({
      appInfo: {
        app_version: "0.1.0",
        database_path: "/tmp/apioteam.db",
        is_portable: false,
        client_id: "019b8a01-aaaa-7000-8000-000000000001",
        theme: "light",
      },
      tree: {
        projects: [
          {
            id: "proj-1",
            name: "Payments API",
            save_state: "clean",
            created_at: "2026-12-29T10:00:00Z",
            collections: [
              {
                id: "col-1",
                project_id: "proj-1",
                name: "Receipts",
                save_state: "clean",
                created_at: "2026-12-29T10:01:00Z",
                requests: [
                  {
                    id: "req-1",
                    collection_id: "col-1",
                    project_id: "proj-1",
                    name: "List Receipts",
                    method: "GET",
                    save_state: "clean",
                    created_at: "2026-12-29T10:02:00Z",
                  },
                  {
                    id: "req-2",
                    collection_id: "col-1",
                    project_id: "proj-1",
                    name: "Create Receipt",
                    method: "POST",
                    save_state: "draft",
                    created_at: "2026-12-29T10:03:00Z",
                  },
                ],
              },
            ],
          },
        ],
      },
      theme: "light",
      shortcuts: DEFAULT_SHORTCUTS,
      sidebarCollapsed: false,
      sidebarWidth: 268,
      historyCollapsed: false,
      historyHeight: 168,
      expandedProjects: { "proj-1": true },
      expandedCollections: { "col-1": true },
      selectedProjectId: "proj-1",
      selectedCollectionId: "col-1",
      selectedRequestId: null,
      openTabs: [
        {
          requestId: "req-1",
          title: "List Receipts",
          method: "GET",
          projectName: "Payments API",
          collectionName: "Receipts",
          saveState: "clean",
        },
        {
          requestId: "req-2",
          title: "Create Receipt",
          method: "POST",
          projectName: "Payments API",
          collectionName: "Receipts",
          saveState: "draft",
        },
      ],
      activeDocument: null,
      statusMessage: null,
    });
  });

  it("renders the three primary desktop regions, toolbar selectors, and status bar", () => {
    render(<App />);
    expect(screen.getByLabelText("Top toolbar")).toBeInTheDocument();
    expect(screen.getByLabelText("Project tree")).toBeInTheDocument();
    expect(screen.getByLabelText("Request workspace")).toBeInTheDocument();
    expect(screen.getByLabelText("Response history")).toBeInTheDocument();
    expect(screen.getByLabelText("Status bar")).toBeInTheDocument();
    expect(screen.getByLabelText("Select project")).toBeInTheDocument();
  });

  it("filters projects and requests in the sidebar tree", () => {
    render(<App />);
    const filterInput = screen.getByLabelText("Filter projects and requests");
    fireEvent.change(filterInput, { target: { value: "Create" } });

    expect(screen.getByRole("button", { name: "Create Receipt" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "List Receipts" })).not.toBeInTheDocument();
  });

  it("opens Application Settings modal and switches between Storage, Appearance, and Shortcuts", () => {
    render(<App />);
    fireEvent.click(screen.getByLabelText("Settings"));

    expect(screen.getByRole("dialog", { name: "Application Settings" })).toBeInTheDocument();
    expect(screen.getByText("Local SQLite Database")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Shortcuts/i }));
    expect(screen.getByText("Save / Commit (SQLite)")).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText("Close settings"));
    expect(
      screen.queryByRole("dialog", { name: "Application Settings" }),
    ).not.toBeInTheDocument();
  });

  it("reorders and cycles open request tabs in the UI store", () => {
    useUiStore.getState().reorderTabs(0, 1);
    const tabs = useUiStore.getState().openTabs;
    expect(tabs.map((t) => t.requestId)).toEqual(["req-2", "req-1"]);

    useUiStore.setState({ selectedRequestId: "req-2" });
    expect(useUiStore.getState().cycleTab(1)).toBe("req-1");
    expect(useUiStore.getState().cycleTab(-1)).toBe("req-1");
  });

  it("toggles Light/Dark theme class on document root", () => {
    render(<App />);
    expect(document.documentElement.classList.contains("dark")).toBe(false);

    fireEvent.click(screen.getByLabelText("Toggle theme"));
    expect(document.documentElement.classList.contains("dark")).toBe(true);
  });
});
