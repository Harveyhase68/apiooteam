import { render, screen, fireEvent } from "@testing-library/react";
import { describe, expect, it, beforeEach, vi } from "vitest";
import { App } from "./App";
import { ProjectTree } from "../features/sidebar/ProjectTree";
import { DEFAULT_SHORTCUTS } from "../ipc/types";
import { useUiStore } from "../stores/useUiStore";

describe("ApiOTeam Desktop Shell, Sidebar & Import/Export", () => {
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

  it("opens Portable JSON Import / Export modal from toolbar and switches tabs", () => {
    render(<App />);
    fireEvent.click(screen.getByLabelText("Import and Export"));

    expect(
      screen.getByRole("dialog", { name: "Import and Export JSON Repository" }),
    ).toBeInTheDocument();
    expect(screen.getByText("format_version: 1")).toBeInTheDocument();
    expect(screen.getByText("Complete Project Repository")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /^Import$/i }));
    expect(
      screen.getByText(
        /Repository Folder, Project\/Collection Folder, or JSON File Path/i,
      ),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Inspect/i })).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText("Close import export modal"));
    expect(
      screen.queryByRole("dialog", {
        name: "Import and Export JSON Repository",
      }),
    ).not.toBeInTheDocument();
  });

  it("opens Synchronization Center modal and switches between Sync, Storage Providers, and Conflicts tabs", () => {
    render(<App />);
    fireEvent.click(screen.getByLabelText("Synchronization Center"));

    expect(
      screen.getByRole("dialog", { name: "Synchronization Center" }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/Explicit User-Triggered Sync/i),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Storage Providers/i }));
    expect(screen.getByText("Add Storage Provider")).toBeInTheDocument();
    const providerSelect = screen.getByLabelText("Provider type");
    fireEvent.change(providerSelect, { target: { value: "github" } });
    expect(screen.getByText("Owner / Organization")).toBeInTheDocument();
    fireEvent.change(providerSelect, { target: { value: "gitlab" } });
    expect(screen.getByText("GitLab Instance URL")).toBeInTheDocument();
    fireEvent.change(providerSelect, { target: { value: "google_drive" } });
    expect(
      screen.getByText("Google OAuth Client ID (BYO)"),
    ).toBeInTheDocument();
    fireEvent.change(providerSelect, { target: { value: "onedrive" } });
    expect(
      screen.getByText("Microsoft Entra / Azure Client ID (BYO)"),
    ).toBeInTheDocument();
    fireEvent.change(providerSelect, { target: { value: "dropbox" } });
    expect(
      screen.getByText("Dropbox App Key / Client ID (BYO)"),
    ).toBeInTheDocument();
    fireEvent.change(providerSelect, { target: { value: "icloud_drive" } });
    expect(
      screen.getByText(/Best-Effort Eventual Lock/i),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /^Conflicts/i }));
    expect(
      screen.getByText(/No unresolved sync conflicts/i),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText("Close sync center"));
    expect(
      screen.queryByRole("dialog", { name: "Synchronization Center" }),
    ).not.toBeInTheDocument();
  });

  it("selects a request on a single left mouseDown anywhere on the row including the HTTP method badge", () => {
    const onOpenRequest = vi.fn();
    const state = useUiStore.getState();

    render(
      <ProjectTree
        tree={state.tree}
        width={268}
        expandedProjects={{ "proj-1": true }}
        expandedCollections={{ "col-1": true }}
        selectedProjectId="proj-1"
        selectedCollectionId="col-1"
        selectedRequestId="req-1"
        onToggleProject={vi.fn()}
        onToggleCollection={vi.fn()}
        onSelectProject={vi.fn()}
        onSelectCollection={vi.fn()}
        onOpenRequest={onOpenRequest}
        onCreateCollection={vi.fn()}
        onCreateRequest={vi.fn()}
        onOpenEntitySettings={vi.fn()}
        onExport={vi.fn()}
        onRename={vi.fn()}
        onDuplicate={vi.fn()}
        onDelete={vi.fn()}
        onSaveRequestAs={vi.fn()}
        onDiscardRequestDraft={vi.fn()}
        onMoveRequest={vi.fn()}
        onReorderRequests={vi.fn()}
        onReorderCollections={vi.fn()}
      />,
    );

    // Clicking directly on the "POST" method badge selects immediately on mouseDown
    fireEvent.mouseDown(screen.getByText("POST"), { button: 0 });
    expect(onOpenRequest).toHaveBeenCalledWith("req-2");

    // Clicking the overflow menu button does NOT trigger request selection
    onOpenRequest.mockClear();
    fireEvent.mouseDown(screen.getByLabelText("Request menu for Create Receipt"), {
      button: 0,
    });
    expect(onOpenRequest).not.toHaveBeenCalled();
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
