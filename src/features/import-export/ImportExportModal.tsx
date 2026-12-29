import { useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  FolderOpen,
  ShieldCheck,
  Upload,
  X,
} from "lucide-react";
import { api, isTauriRuntime } from "../../ipc/commands";
import type {
  CollisionStrategyDto,
  ExportSummaryDto,
  ImportPreflightReportDto,
  ImportSummaryDto,
  ResponseExportScopeDto,
  TreeOverview,
} from "../../ipc/types";

export interface InitialExportTarget {
  kind: "project" | "collection" | "request";
  id: string;
  name: string;
}

interface ImportExportModalProps {
  tree: TreeOverview;
  initialMode: "export" | "import";
  initialExportTarget?: InitialExportTarget | null;
  onImported: (summary: ImportSummaryDto) => void;
  onClose: () => void;
}

export function ImportExportModal({
  tree,
  initialMode,
  initialExportTarget,
  onImported,
  onClose,
}: ImportExportModalProps) {
  const [mode, setMode] = useState<"export" | "import">(initialMode);

  // Export state
  const [exportScope, setExportScope] = useState<
    "project" | "collection" | "request"
  >(initialExportTarget?.kind ?? "project");
  const [selectedId, setSelectedId] = useState<string>(
    initialExportTarget?.id ?? tree.projects[0]?.id ?? "",
  );
  const [targetDir, setTargetDir] = useState("");
  const [includeResponses, setIncludeResponses] =
    useState<ResponseExportScopeDto>("saved_examples_only");
  const [compressAssets, setCompressAssets] = useState(true);
  const [exportBusy, setExportBusy] = useState(false);
  const [exportSummary, setExportSummary] = useState<ExportSummaryDto | null>(
    null,
  );
  const [exportError, setExportError] = useState<string | null>(null);

  // Import state
  const [sourcePath, setSourcePath] = useState("");
  const [preflight, setPreflight] = useState<ImportPreflightReportDto | null>(
    null,
  );
  const [collisionStrategy, setCollisionStrategy] =
    useState<CollisionStrategyDto>("skip");
  const [importTargetProjectId, setImportTargetProjectId] = useState<string>(
    tree.projects[0]?.id ?? "",
  );
  const [importTargetCollectionId, setImportTargetCollectionId] =
    useState<string>(tree.projects[0]?.collections[0]?.id ?? "");
  const [importBusy, setImportBusy] = useState(false);
  const [importSummary, setImportSummary] = useState<ImportSummaryDto | null>(
    null,
  );
  const [importError, setImportError] = useState<string | null>(null);

  const allCollections = tree.projects.flatMap((p) =>
    p.collections.map((c) => ({ ...c, projectName: p.name })),
  );
  const allRequests = tree.projects.flatMap((p) =>
    p.collections.flatMap((c) =>
      c.requests.map((r) => ({
        ...r,
        projectName: p.name,
        collectionName: c.name,
      })),
    ),
  );

  const handleExport = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!isTauriRuntime() || !selectedId || !targetDir.trim()) return;
    setExportBusy(true);
    setExportError(null);
    setExportSummary(null);
    try {
      let summary: ExportSummaryDto;
      if (exportScope === "project") {
        summary = await api.exportProjectToDir(
          selectedId,
          targetDir,
          includeResponses,
          compressAssets,
        );
      } else if (exportScope === "collection") {
        summary = await api.exportCollectionToDir(
          selectedId,
          targetDir,
          includeResponses,
          compressAssets,
        );
      } else {
        summary = await api.exportRequestToDir(
          selectedId,
          targetDir,
          includeResponses,
          compressAssets,
        );
      }
      setExportSummary(summary);
    } catch (err) {
      setExportError(String(err));
    } finally {
      setExportBusy(false);
    }
  };

  const handlePreflight = async () => {
    if (!isTauriRuntime() || !sourcePath.trim()) return;
    setImportBusy(true);
    setImportError(null);
    setPreflight(null);
    setImportSummary(null);
    try {
      const report = await api.inspectImportPath(sourcePath);
      setPreflight(report);
    } catch (err) {
      setImportError(String(err));
    } finally {
      setImportBusy(false);
    }
  };

  const handleExecuteImport = async () => {
    if (!isTauriRuntime() || !sourcePath.trim() || !preflight) return;
    setImportBusy(true);
    setImportError(null);
    try {
      const summary = await api.executeImportPath({
        sourcePath,
        collisionStrategy,
        targetProjectId:
          preflight.scope === "collection" ? importTargetProjectId : null,
        targetCollectionId:
          preflight.scope === "request" ? importTargetCollectionId : null,
      });
      setImportSummary(summary);
      onImported(summary);
    } catch (err) {
      setImportError(String(err));
    } finally {
      setImportBusy(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Import and Export JSON Repository"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
    >
      <div className="flex max-h-[88vh] w-full max-w-2xl flex-col rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-2xl">
        <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-4 py-3">
          <div className="flex items-center gap-2">
            <h2 className="text-sm font-semibold">
              Portable JSON Repository — Import &amp; Export
            </h2>
            <span className="font-mono-tabular rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[10px] text-[var(--text-muted)]">
              format_version: 1
            </span>
          </div>
          <button
            type="button"
            aria-label="Close import export modal"
            onClick={onClose}
            className="rounded p-1 hover:bg-[var(--bg-subtle)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Mode Tabs */}
        <div className="flex border-b border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-4 pt-1 text-xs">
          <button
            type="button"
            onClick={() => setMode("export")}
            className={`flex items-center gap-1.5 border-b-2 px-3 py-2 font-medium ${
              mode === "export"
                ? "border-[var(--accent)] text-[var(--text-primary)]"
                : "border-transparent text-[var(--text-secondary)]"
            }`}
          >
            <Download className="h-3.5 w-3.5" /> Export
          </button>
          <button
            type="button"
            onClick={() => setMode("import")}
            className={`flex items-center gap-1.5 border-b-2 px-3 py-2 font-medium ${
              mode === "import"
                ? "border-[var(--accent)] text-[var(--text-primary)]"
                : "border-transparent text-[var(--text-secondary)]"
            }`}
          >
            <Upload className="h-3.5 w-3.5" /> Import
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-4 text-xs">
          {mode === "export" ? (
            <form onSubmit={handleExport} className="space-y-4">
              <div className="flex items-start gap-2 rounded border border-teal-500/30 bg-teal-500/10 p-2.5 text-[11px] text-teal-800 dark:text-teal-200">
                <ShieldCheck className="mt-0.5 h-4 w-4 shrink-0" />
                <span>
                  Secrets and OS Keyring credentials are{" "}
                  <strong>excluded by default</strong> (serialized as
                  placeholders). Binary bodies are written separately to{" "}
                  <code>assets/</code> with BLAKE3 hashes (never Base64 inside
                  JSON).
                </span>
              </div>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="block">
                  <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                    Export Scope
                  </span>
                  <select
                    value={exportScope}
                    onChange={(e) => {
                      const next = e.target.value as
                        | "project"
                        | "collection"
                        | "request";
                      setExportScope(next);
                      if (next === "project")
                        setSelectedId(tree.projects[0]?.id ?? "");
                      else if (next === "collection")
                        setSelectedId(allCollections[0]?.id ?? "");
                      else setSelectedId(allRequests[0]?.id ?? "");
                    }}
                    className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
                  >
                    <option value="project">Complete Project Repository</option>
                    <option value="collection">Single Collection</option>
                    <option value="request">Single Request</option>
                  </select>
                </label>

                <label className="block">
                  <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                    Item to Export
                  </span>
                  <select
                    value={selectedId}
                    onChange={(e) => setSelectedId(e.target.value)}
                    className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
                  >
                    {exportScope === "project" &&
                      tree.projects.map((p) => (
                        <option key={p.id} value={p.id}>
                          {p.name}
                        </option>
                      ))}
                    {exportScope === "collection" &&
                      allCollections.map((c) => (
                        <option key={c.id} value={c.id}>
                          {c.projectName} / {c.name}
                        </option>
                      ))}
                    {exportScope === "request" &&
                      allRequests.map((r) => (
                        <option key={r.id} value={r.id}>
                          [{r.method}] {r.projectName} / {r.collectionName} /{" "}
                          {r.name}
                        </option>
                      ))}
                  </select>
                </label>
              </div>

              <label className="block">
                <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                  Target Export Directory Path
                </span>
                <input
                  value={targetDir}
                  onChange={(e) => setTargetDir(e.target.value)}
                  placeholder="C:\Exports\my-api-repo  or  /home/user/my-api-repo"
                  className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
                />
              </label>

              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="block">
                  <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                    Include Response History
                  </span>
                  <select
                    value={includeResponses}
                    onChange={(e) =>
                      setIncludeResponses(
                        e.target.value as ResponseExportScopeDto,
                      )
                    }
                    className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5"
                  >
                    <option value="none">None (Definitions Only)</option>
                    <option value="saved_examples_only">
                      Saved Examples Only
                    </option>
                    <option value="synced_only">
                      Sync-Enabled Responses Only
                    </option>
                    <option value="all">All Recorded Responses</option>
                  </select>
                </label>

                <label className="flex items-center gap-2 self-end pb-1.5">
                  <input
                    type="checkbox"
                    checked={compressAssets}
                    onChange={(e) => setCompressAssets(e.target.checked)}
                  />
                  <span>Compress compressible binary assets with Zstandard</span>
                </label>
              </div>

              {exportError && (
                <div className="rounded border border-rose-500/40 bg-rose-500/10 p-2.5 text-[var(--danger)]">
                  {exportError}
                </div>
              )}

              {exportSummary && (
                <div className="flex items-start gap-2 rounded border border-teal-500/40 bg-teal-500/10 p-3 text-teal-800 dark:text-teal-200">
                  <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0" />
                  <div>
                    <div className="font-semibold">Export Complete</div>
                    <div className="font-mono-tabular mt-1 text-[11px]">
                      {exportSummary.projects_exported} project(s),{" "}
                      {exportSummary.collections_exported} collection(s),{" "}
                      {exportSummary.requests_exported} request(s),{" "}
                      {exportSummary.responses_exported} response(s),{" "}
                      {exportSummary.assets_exported} binary asset(s),{" "}
                      {exportSummary.tombstones_exported} tombstone(s) written
                      to <strong>{exportSummary.target_dir}</strong>.
                    </div>
                  </div>
                </div>
              )}

              <div className="flex justify-end gap-2 pt-2">
                <button
                  type="button"
                  onClick={onClose}
                  className="rounded border border-[var(--border-subtle)] px-3 py-1.5 hover:bg-[var(--bg-subtle)]"
                >
                  Close
                </button>
                <button
                  type="submit"
                  disabled={exportBusy || !selectedId || !targetDir.trim()}
                  className="flex items-center gap-1.5 rounded bg-[var(--accent)] px-4 py-1.5 font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
                >
                  <Download className="h-3.5 w-3.5" />
                  {exportBusy ? "Exporting..." : "Export JSON"}
                </button>
              </div>
            </form>
          ) : (
            <div className="space-y-4">
              <div className="space-y-2">
                <label className="block">
                  <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                    Repository Folder, Project/Collection Folder, or JSON File
                    Path
                  </span>
                  <div className="flex gap-2">
                    <input
                      value={sourcePath}
                      onChange={(e) => {
                        setSourcePath(e.target.value);
                        setPreflight(null);
                        setImportSummary(null);
                      }}
                      placeholder="C:\Exports\my-api-repo  or  .../request.json"
                      className="font-mono-tabular flex-1 rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
                    />
                    <button
                      type="button"
                      disabled={importBusy || !sourcePath.trim()}
                      onClick={handlePreflight}
                      className="flex items-center gap-1.5 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 font-medium hover:bg-[var(--bg-hover)] disabled:opacity-40"
                    >
                      <FolderOpen className="h-3.5 w-3.5" /> Inspect
                    </button>
                  </div>
                </label>
              </div>

              {importError && (
                <div className="rounded border border-rose-500/40 bg-rose-500/10 p-2.5 text-[var(--danger)]">
                  {importError}
                </div>
              )}

              {preflight && (
                <div className="space-y-3 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-3">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold capitalize">
                      Detected Scope: {preflight.scope}
                    </span>
                    <span className="font-mono-tabular text-[11px] text-[var(--text-muted)]">
                      format_version {preflight.format_version}
                    </span>
                  </div>

                  <div className="grid grid-cols-5 gap-2 text-center font-mono-tabular text-[11px]">
                    <div className="rounded bg-[var(--bg-surface)] p-1.5">
                      <div className="font-bold">{preflight.projects_count}</div>
                      <div className="text-[10px] text-[var(--text-muted)]">
                        Projects
                      </div>
                    </div>
                    <div className="rounded bg-[var(--bg-surface)] p-1.5">
                      <div className="font-bold">
                        {preflight.collections_count}
                      </div>
                      <div className="text-[10px] text-[var(--text-muted)]">
                        Collections
                      </div>
                    </div>
                    <div className="rounded bg-[var(--bg-surface)] p-1.5">
                      <div className="font-bold">{preflight.requests_count}</div>
                      <div className="text-[10px] text-[var(--text-muted)]">
                        Requests
                      </div>
                    </div>
                    <div className="rounded bg-[var(--bg-surface)] p-1.5">
                      <div className="font-bold">
                        {preflight.responses_count}
                      </div>
                      <div className="text-[10px] text-[var(--text-muted)]">
                        Responses
                      </div>
                    </div>
                    <div className="rounded bg-[var(--bg-surface)] p-1.5">
                      <div className="font-bold">
                        {preflight.tombstones_count}
                      </div>
                      <div className="text-[10px] text-[var(--text-muted)]">
                        Tombstones
                      </div>
                    </div>
                  </div>

                  {/* Target selectors for standalone Collection / Request imports */}
                  {preflight.scope === "collection" && (
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Import Collection Into Project
                      </span>
                      <select
                        value={importTargetProjectId}
                        onChange={(e) =>
                          setImportTargetProjectId(e.target.value)
                        }
                        className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      >
                        {tree.projects.map((p) => (
                          <option key={p.id} value={p.id}>
                            {p.name}
                          </option>
                        ))}
                      </select>
                    </label>
                  )}

                  {preflight.scope === "request" && (
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Import Request Into Collection
                      </span>
                      <select
                        value={importTargetCollectionId}
                        onChange={(e) =>
                          setImportTargetCollectionId(e.target.value)
                        }
                        className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      >
                        {allCollections.map((c) => (
                          <option key={c.id} value={c.id}>
                            {c.projectName} / {c.name}
                          </option>
                        ))}
                      </select>
                    </label>
                  )}

                  {/* Duplicate UUID / Tombstone Collisions */}
                  {preflight.collisions.length > 0 && (
                    <div className="space-y-2 rounded border border-amber-500/40 bg-amber-500/10 p-2.5">
                      <div className="flex items-center gap-1.5 font-semibold text-amber-700 dark:text-amber-300">
                        <AlertTriangle className="h-4 w-4 shrink-0" />
                        {preflight.collisions.length} Duplicate UUID / Tombstone
                        Collision(s) Detected
                      </div>
                      <ul className="max-h-28 space-y-1 overflow-y-auto font-mono-tabular text-[11px]">
                        {preflight.collisions.map((c) => (
                          <li key={`${c.entity_type}-${c.entity_id}`}>
                            {c.kind === "duplicate_active"
                              ? `[${c.entity_type}] "${c.incoming_name}" (rev ${c.incoming_revision}) collides with local "${c.existing_name}" (rev ${c.existing_revision})`
                              : `[${c.entity_type}] "${c.incoming_name}" matches locally deleted tombstone (${c.entity_id})`}
                          </li>
                        ))}
                      </ul>
                      <label className="block pt-1">
                        <span className="mb-1 block font-medium">
                          Collision Handling Policy
                        </span>
                        <select
                          value={collisionStrategy}
                          onChange={(e) =>
                            setCollisionStrategy(
                              e.target.value as CollisionStrategyDto,
                            )
                          }
                          className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-1"
                        >
                          <option value="skip">
                            Skip Existing Items (Keep Local Untouched)
                          </option>
                          <option value="import_as_copy">
                            Import as Copy (Generate Fresh UUIDv7s &amp; Remap
                            Links)
                          </option>
                          <option value="overwrite">
                            Overwrite Active Local Items (Explicit Confirmation)
                          </option>
                        </select>
                      </label>
                    </div>
                  )}
                </div>
              )}

              {importSummary && (
                <div className="flex items-start gap-2 rounded border border-teal-500/40 bg-teal-500/10 p-3 text-teal-800 dark:text-teal-200">
                  <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0" />
                  <div>
                    <div className="font-semibold">Import Complete</div>
                    <div className="font-mono-tabular mt-1 text-[11px]">
                      Imported {importSummary.projects_imported} project(s),{" "}
                      {importSummary.collections_imported} collection(s),{" "}
                      {importSummary.requests_imported} request(s),{" "}
                      {importSummary.responses_imported} response(s) · Skipped:{" "}
                      {importSummary.skipped_count} · Remapped UUIDv7s:{" "}
                      {importSummary.remapped_uuids}
                    </div>
                  </div>
                </div>
              )}

              <div className="flex justify-end gap-2 pt-2">
                <button
                  type="button"
                  onClick={onClose}
                  className="rounded border border-[var(--border-subtle)] px-3 py-1.5 hover:bg-[var(--bg-subtle)]"
                >
                  Close
                </button>
                <button
                  type="button"
                  disabled={importBusy || !preflight}
                  onClick={handleExecuteImport}
                  className="flex items-center gap-1.5 rounded bg-[var(--accent)] px-4 py-1.5 font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
                >
                  <Upload className="h-3.5 w-3.5" />
                  {importBusy ? "Importing..." : "Run Safe Import"}
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
