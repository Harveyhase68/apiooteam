import { useEffect, useState } from "react";
import {
  AlertTriangle,
  Archive,
  CheckCircle2,
  CloudDownload,
  GitBranch,
  HardDrive,
  Link2,
  Lock,
  Plus,
  RefreshCw,
  Server,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  Unlink,
  X,
} from "lucide-react";
import { api, isTauriRuntime } from "../../ipc/commands";
import type {
  BackupReportDto,
  ConflictPolicyDto,
  LockGuaranteeDto,
  ProjectSyncBindingDto,
  ProviderHealthResultDto,
  ProviderKindDto,
  ProviderModeDto,
  RemoteRepositoryManifestDto,
  ResponseExportScopeDto,
  StorageProviderRecordDto,
  SyncConflictRecordDto,
  SyncPolicyDto,
  SyncReportDto,
  TreeOverview,
} from "../../ipc/types";

interface SyncCenterModalProps {
  tree: TreeOverview;
  selectedProjectId: string | null;
  initialTab?: "sync" | "providers" | "conflicts";
  onSynced: (message: string) => void;
  onClose: () => void;
}

const PROVIDER_KIND_LABELS: Record<ProviderKindDto, string> = {
  local_fs: "Local Filesystem",
  nas: "Local NAS / Network Share",
  github: "GitHub Repository",
  gitlab: "GitLab Repository",
  google_drive: "Google Drive (Phase 7)",
  onedrive: "Microsoft OneDrive (Phase 7)",
  icloud_drive: "Apple iCloud Drive (Phase 7)",
  dropbox: "Dropbox (Phase 7)",
};

function lockBadge(guarantee: LockGuaranteeDto) {
  switch (guarantee) {
    case "strong_exclusive":
      return {
        label: "Strong Exclusive Lock",
        cls: "border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300",
      };
    case "optimistic_cas":
      return {
        label: "Optimistic CAS + Read-Back",
        cls: "border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300",
      };
    case "best_effort_eventual":
      return {
        label: "Best-Effort Eventual",
        cls: "border-rose-500/40 bg-rose-500/10 text-rose-700 dark:text-rose-300",
      };
  }
}

export function SyncCenterModal({
  tree,
  selectedProjectId,
  initialTab = "sync",
  onSynced,
  onClose,
}: SyncCenterModalProps) {
  const [tab, setTab] = useState<"sync" | "providers" | "conflicts">(initialTab);
  const [providers, setProviders] = useState<StorageProviderRecordDto[]>([]);
  const [bindings, setBindings] = useState<ProjectSyncBindingDto[]>([]);
  const [conflicts, setConflicts] = useState<SyncConflictRecordDto[]>([]);
  const [activeProjectId, setActiveProjectId] = useState<string>(
    selectedProjectId ?? tree.projects[0]?.id ?? "",
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [infoMsg, setInfoMsg] = useState<string | null>(null);

  // Sync & Backup state
  const [bindProviderId, setBindProviderId] = useState("");
  const [bindRemoteRoot, setBindRemoteRoot] = useState("");
  const [bindSyncResponses, setBindSyncResponses] = useState(false);
  const [bindSyncPolicy, setBindSyncPolicy] = useState<SyncPolicyDto>("manual");
  const [bindConflictPolicy, setBindConflictPolicy] =
    useState<ConflictPolicyDto>("prompt");
  const [lastSyncReport, setLastSyncReport] = useState<SyncReportDto | null>(
    null,
  );
  const [lastBackupReport, setLastBackupReport] =
    useState<BackupReportDto | null>(null);
  const [backupScope, setBackupScope] =
    useState<ResponseExportScopeDto>("saved_examples_only");
  const [staleDetected, setStaleDetected] = useState(false);

  // Remote Pull state
  const [remoteInspectProviderId, setRemoteInspectProviderId] = useState("");
  const [remoteManifest, setRemoteManifest] =
    useState<RemoteRepositoryManifestDto | null>(null);

  // Provider editor state
  const [editingProviderId, setEditingProviderId] = useState<string | null>(
    null,
  );
  const [provName, setProvName] = useState("");
  const [provType, setProvType] = useState<ProviderKindDto>("local_fs");
  const [provMode, setProvMode] = useState<ProviderModeDto>("sync");
  const [provDefault, setProvDefault] = useState(false);
  const [provRootPath, setProvRootPath] = useState("");
  const [provGhOwner, setProvGhOwner] = useState("");
  const [provGhRepo, setProvGhRepo] = useState("");
  const [provGhBranch, setProvGhBranch] = useState("main");
  const [provGhBasePath, setProvGhBasePath] = useState("");
  const [provGhApiUrl, setProvGhApiUrl] = useState("https://api.github.com");
  const [provGlBaseUrl, setProvGlBaseUrl] = useState("https://gitlab.com");
  const [provGlProject, setProvGlProject] = useState("");
  const [provGlBranch, setProvGlBranch] = useState("main");
  const [provGlBasePath, setProvGlBasePath] = useState("");
  const [provToken, setProvToken] = useState("");
  const [healthMap, setHealthMap] = useState<
    Record<string, ProviderHealthResultDto>
  >({});

  // Conflict resolution state
  const [selectedConflictId, setSelectedConflictId] = useState<string | null>(
    null,
  );
  const [customMergeJson, setCustomMergeJson] = useState("");
  const [showCustomEditor, setShowCustomEditor] = useState(false);

  const loadAll = async () => {
    if (!isTauriRuntime()) return;
    try {
      const [provs, binds, confs] = await Promise.all([
        api.listStorageProviders(),
        api.listProjectSyncBindings(),
        api.listProjectConflicts(null, false),
      ]);
      setProviders(provs);
      setBindings(binds);
      setConflicts(confs);
      if (!bindProviderId && provs.length > 0) {
        setBindProviderId(provs[0].id);
        setRemoteInspectProviderId(provs[0].id);
      }
      if (!selectedConflictId && confs.length > 0) {
        setSelectedConflictId(confs[0].id);
      }
    } catch (err) {
      setError(String(err));
    }
  };

  useEffect(() => {
    loadAll();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const currentBinding = bindings.find((b) => b.project_id === activeProjectId);
  const currentProvider = currentBinding
    ? providers.find((p) => p.id === currentBinding.provider_id)
    : undefined;
  const projectConflicts = conflicts.filter(
    (c) => !activeProjectId || c.project_id === activeProjectId,
  );
  const selectedConflict =
    conflicts.find((c) => c.id === selectedConflictId) ??
    projectConflicts[0] ??
    null;

  useEffect(() => {
    if (currentBinding) {
      setBindProviderId(currentBinding.provider_id);
      setBindRemoteRoot(currentBinding.remote_root_path);
      setBindSyncResponses(currentBinding.sync_responses);
      setBindSyncPolicy(currentBinding.sync_policy);
      setBindConflictPolicy(currentBinding.conflict_policy);
    }
  }, [currentBinding]);

  const resetProviderForm = () => {
    setEditingProviderId(null);
    setProvName("");
    setProvType("local_fs");
    setProvMode("sync");
    setProvDefault(false);
    setProvRootPath("");
    setProvGhOwner("");
    setProvGhRepo("");
    setProvGhBranch("main");
    setProvGhBasePath("");
    setProvGhApiUrl("https://api.github.com");
    setProvGlBaseUrl("https://gitlab.com");
    setProvGlProject("");
    setProvGlBranch("main");
    setProvGlBasePath("");
    setProvToken("");
  };

  const handleSaveProvider = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!isTauriRuntime()) return;
    if (!provName.trim()) {
      setError("Provider name is required.");
      return;
    }

    let configObj: Record<string, unknown> = {};
    if (provType === "local_fs") {
      if (!provRootPath.trim()) {
        setError("Root folder path is required.");
        return;
      }
      configObj = { root_path: provRootPath.trim() };
    } else if (provType === "nas") {
      if (!provRootPath.trim()) {
        setError("Mounted NAS/SMB/NFS path is required.");
        return;
      }
      configObj = { mount_path: provRootPath.trim(), verify_readback: true };
    } else if (provType === "github") {
      if (!provGhOwner.trim() || !provGhRepo.trim()) {
        setError("GitHub owner and repository name are required.");
        return;
      }
      configObj = {
        owner: provGhOwner.trim(),
        repo: provGhRepo.trim(),
        branch: provGhBranch.trim() || "main",
        base_path: provGhBasePath.trim(),
        api_base_url: provGhApiUrl.trim() || "https://api.github.com",
      };
    } else if (provType === "gitlab") {
      if (!provGlProject.trim()) {
        setError("GitLab project path (group/repo) or ID is required.");
        return;
      }
      configObj = {
        base_url: provGlBaseUrl.trim() || "https://gitlab.com",
        project_id_or_path: provGlProject.trim(),
        branch: provGlBranch.trim() || "main",
        base_path: provGlBasePath.trim(),
        use_oauth_bearer: false,
      };
    }

    setBusy(true);
    setError(null);
    setInfoMsg(null);
    try {
      const saved = await api.saveStorageProvider({
        id: editingProviderId,
        name: provName.trim(),
        provider_type: provType,
        mode: provMode,
        config_json: JSON.stringify(configObj),
        secret_token: provToken.trim() ? provToken.trim() : null,
        is_default: provDefault,
      });
      await loadAll();
      setBindProviderId(saved.id);
      resetProviderForm();
      setInfoMsg(
        `Saved storage provider "${saved.name}"${saved.credential_ref ? " (token stored securely in OS Keyring)" : ""}.`,
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleTestProvider = async (id: string) => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setError(null);
    try {
      const res = await api.testStorageProvider(id);
      setHealthMap((prev) => ({ ...prev, [id]: res }));
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDeleteProvider = async (id: string) => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setError(null);
    try {
      await api.deleteStorageProvider(id);
      await loadAll();
      setInfoMsg("Storage provider deleted.");
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleBindProject = async () => {
    if (!isTauriRuntime() || !activeProjectId || !bindProviderId) return;
    setBusy(true);
    setError(null);
    setInfoMsg(null);
    try {
      await api.bindProjectToProvider({
        project_id: activeProjectId,
        provider_id: bindProviderId,
        remote_root_path: bindRemoteRoot.trim(),
        sync_responses: bindSyncResponses,
        sync_policy: bindSyncPolicy,
        conflict_policy: bindConflictPolicy,
      });
      await loadAll();
      setInfoMsg("Project sync binding saved.");
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleUnbindProject = async () => {
    if (!isTauriRuntime() || !activeProjectId) return;
    setBusy(true);
    setError(null);
    try {
      await api.unbindProjectFromProvider(activeProjectId);
      await loadAll();
      setInfoMsg("Project unbound from remote provider (local SQLite data untouched).");
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSyncNow = async (allowStale = false) => {
    if (!isTauriRuntime() || !activeProjectId) return;
    setBusy(true);
    setError(null);
    setInfoMsg(null);
    setStaleDetected(false);
    setLastSyncReport(null);
    try {
      const report = await api.syncProjectNow(activeProjectId, allowStale);
      setLastSyncReport(report);
      await loadAll();
      onSynced(
        `Sync complete (rev ${report.new_revision}): ${report.pushed_entities} pushed, ${report.pulled_entities} pulled, ${report.merged_entities} merged, ${report.conflicts_detected} conflict(s).`,
      );
      if (report.conflicts_detected > 0) {
        setTab("conflicts");
      }
    } catch (err) {
      const msg = String(err);
      if (msg.toLowerCase().includes("stale")) {
        setStaleDetected(true);
      }
      setError(msg);
      await loadAll();
    } finally {
      setBusy(false);
    }
  };

  const handleBackupNow = async () => {
    if (!isTauriRuntime() || !activeProjectId || !bindProviderId) return;
    setBusy(true);
    setError(null);
    setLastBackupReport(null);
    try {
      const report = await api.backupProjectNow({
        projectId: activeProjectId,
        providerId: bindProviderId,
        remoteRootPath: bindRemoteRoot.trim() || null,
        includeResponses: backupScope,
      });
      setLastBackupReport(report);
      onSynced(
        `Backup snapshot written (${report.files_written} files, ${report.assets_written} assets).`,
      );
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleInspectRemote = async () => {
    if (!isTauriRuntime() || !remoteInspectProviderId) return;
    setBusy(true);
    setError(null);
    try {
      const manifest = await api.listRemoteRepositoryProjects(
        remoteInspectProviderId,
        bindRemoteRoot.trim() || null,
      );
      setRemoteManifest(manifest);
      if (!manifest) {
        setInfoMsg("No repository.json found yet on this provider.");
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handlePullRemoteProject = async (projId: string, projName: string) => {
    if (!isTauriRuntime() || !remoteInspectProviderId) return;
    setBusy(true);
    setError(null);
    try {
      await api.pullRemoteProjectNow({
        providerId: remoteInspectProviderId,
        projectId: projId,
        remoteRootPath: bindRemoteRoot.trim() || null,
        syncResponses: bindSyncResponses,
      });
      await loadAll();
      setActiveProjectId(projId);
      onSynced(`Pulled remote project "${projName}" into local SQLite.`);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleResolveConflict = async (
    conflictId: string,
    strategy: "keep_local" | "keep_remote" | "custom_merged" | "keep_both",
  ) => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setError(null);
    try {
      const resolution =
        strategy === "custom_merged"
          ? { strategy: "custom_merged" as const, merged_payload_json: customMergeJson }
          : { strategy };
      await api.resolveSyncConflict(conflictId, resolution);
      setShowCustomEditor(false);
      await loadAll();
      onSynced(`Conflict resolved (${strategy.replace("_", " ")}). Run Sync to push resolution.`);
    } catch (err) {
      setError(String(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Synchronization Center"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
    >
      <div className="flex max-h-[90vh] w-full max-w-4xl flex-col rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-4 py-3">
          <div className="flex items-center gap-2">
            <RefreshCw className="h-4 w-4 text-[var(--accent)]" />
            <h2 className="text-sm font-semibold">
              Synchronization, Storage Providers &amp; Conflicts
            </h2>
            <span className="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[10px] text-[var(--text-muted)]">
              Explicit User-Triggered Sync
            </span>
          </div>
          <button
            type="button"
            aria-label="Close sync center"
            onClick={onClose}
            className="rounded p-1 hover:bg-[var(--bg-subtle)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Navigation Tabs */}
        <div className="flex border-b border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-4 pt-1 text-xs">
          <button
            type="button"
            onClick={() => setTab("sync")}
            className={`flex items-center gap-1.5 border-b-2 px-3 py-2 font-medium ${
              tab === "sync"
                ? "border-[var(--accent)] text-[var(--text-primary)]"
                : "border-transparent text-[var(--text-secondary)]"
            }`}
          >
            <RefreshCw className="h-3.5 w-3.5" /> Project Sync &amp; Backup
          </button>
          <button
            type="button"
            onClick={() => setTab("providers")}
            className={`flex items-center gap-1.5 border-b-2 px-3 py-2 font-medium ${
              tab === "providers"
                ? "border-[var(--accent)] text-[var(--text-primary)]"
                : "border-transparent text-[var(--text-secondary)]"
            }`}
          >
            <Server className="h-3.5 w-3.5" /> Storage Providers (
            {providers.length})
          </button>
          <button
            type="button"
            onClick={() => setTab("conflicts")}
            className={`flex items-center gap-1.5 border-b-2 px-3 py-2 font-medium ${
              tab === "conflicts"
                ? "border-[var(--accent)] text-[var(--text-primary)]"
                : "border-transparent text-[var(--text-secondary)]"
            }`}
          >
            <AlertTriangle
              className={`h-3.5 w-3.5 ${
                conflicts.length > 0 ? "text-rose-500" : ""
              }`}
            />
            Conflicts
            {conflicts.length > 0 && (
              <span className="rounded-full bg-rose-500 px-1.5 text-[10px] font-bold text-white">
                {conflicts.length}
              </span>
            )}
          </button>
        </div>

        {/* Banners */}
        {(error || infoMsg) && (
          <div className="space-y-1.5 border-b border-[var(--border-subtle)] px-4 py-2 text-xs">
            {error && (
              <div className="flex items-start justify-between gap-2 rounded border border-rose-500/40 bg-rose-500/10 p-2 text-rose-700 dark:text-rose-300">
                <span>{error}</span>
                {staleDetected && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => handleSyncNow(true)}
                    className="shrink-0 rounded bg-rose-600 px-2 py-1 text-[11px] font-medium text-white hover:bg-rose-700"
                  >
                    Reconcile Stale Client
                  </button>
                )}
              </div>
            )}
            {infoMsg && (
              <div className="flex items-center gap-1.5 rounded border border-teal-500/40 bg-teal-500/10 p-2 text-teal-800 dark:text-teal-200">
                <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
                <span>{infoMsg}</span>
              </div>
            )}
          </div>
        )}

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-4 text-xs">
          {/* ============================================================== */}
          {/* TAB 1: PROJECT SYNC & BACKUP                                   */}
          {/* ============================================================== */}
          {tab === "sync" && (
            <div className="space-y-4">
              <div className="rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-3">
                <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span className="font-semibold">Target Project:</span>
                    <select
                      aria-label="Sync target project"
                      value={activeProjectId}
                      onChange={(e) => setActiveProjectId(e.target.value)}
                      className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-1 text-xs"
                    >
                      {tree.projects.length === 0 && (
                        <option value="">No local projects yet</option>
                      )}
                      {tree.projects.map((p) => (
                        <option key={p.id} value={p.id}>
                          {p.name}
                        </option>
                      ))}
                    </select>
                  </div>

                  {currentBinding && (
                    <div className="font-mono-tabular flex items-center gap-2 text-[11px] text-[var(--text-secondary)]">
                      <span>Rev {currentBinding.last_synced_revision}</span>
                      <span>·</span>
                      <span>
                        {currentBinding.last_synced_at
                          ? `Last synced ${new Date(currentBinding.last_synced_at).toLocaleString()}`
                          : "Never synced yet"}
                      </span>
                    </div>
                  )}
                </div>

                {providers.length === 0 ? (
                  <div className="rounded border border-dashed border-[var(--border-strong)] p-4 text-center text-[var(--text-secondary)]">
                    <p className="mb-2">
                      No storage providers configured yet. Add a Local
                      Filesystem, NAS, GitHub, or GitLab provider first.
                    </p>
                    <button
                      type="button"
                      onClick={() => setTab("providers")}
                      className="inline-flex items-center gap-1 rounded bg-[var(--accent)] px-3 py-1.5 font-medium text-white hover:bg-[var(--accent-hover)]"
                    >
                      <Plus className="h-3.5 w-3.5" /> Configure Storage Provider
                    </button>
                  </div>
                ) : (
                  <div className="space-y-3">
                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                      <label className="block">
                        <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                          Storage Provider
                        </span>
                        <select
                          value={bindProviderId}
                          onChange={(e) => setBindProviderId(e.target.value)}
                          className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                        >
                          {providers.map((p) => (
                            <option key={p.id} value={p.id}>
                              {p.name} ({PROVIDER_KIND_LABELS[p.provider_type]}{" "}
                              — {p.mode})
                            </option>
                          ))}
                        </select>
                      </label>

                      <label className="block">
                        <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                          Remote Subfolder (optional)
                        </span>
                        <input
                          value={bindRemoteRoot}
                          onChange={(e) => setBindRemoteRoot(e.target.value)}
                          placeholder="e.g. team-apis (leave empty for repo root)"
                          className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
                        />
                      </label>

                      <label className="block">
                        <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                          Sync Policy
                        </span>
                        <select
                          value={bindSyncPolicy}
                          onChange={(e) =>
                            setBindSyncPolicy(e.target.value as SyncPolicyDto)
                          }
                          className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                        >
                          <option value="manual">
                            Manual (Explicit Sync Only — Recommended)
                          </option>
                          <option value="on_save">
                            Prompt on Save (Reminder)
                          </option>
                          <option value="periodic">
                            Periodic Background Check
                          </option>
                        </select>
                      </label>

                      <label className="block">
                        <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                          Conflict Handling
                        </span>
                        <select
                          value={bindConflictPolicy}
                          onChange={(e) =>
                            setBindConflictPolicy(
                              e.target.value as ConflictPolicyDto,
                            )
                          }
                          className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                        >
                          <option value="prompt">
                            Preserve Both &amp; Prompt in Conflict Resolver
                            (Safe Default)
                          </option>
                          <option value="keep_both">
                            Auto Keep Both (Duplicate Local as Conflict Copy)
                          </option>
                        </select>
                      </label>
                    </div>

                    <label className="flex items-center gap-2 text-[11px] text-[var(--text-secondary)]">
                      <input
                        type="checkbox"
                        checked={bindSyncResponses}
                        onChange={(e) => setBindSyncResponses(e.target.checked)}
                      />
                      Synchronize responses explicitly marked for sync (off by
                      default to keep repositories lean)
                    </label>

                    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border-subtle)] pt-3">
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          disabled={busy || !activeProjectId || !bindProviderId}
                          onClick={handleBindProject}
                          className="flex items-center gap-1.5 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 font-medium hover:bg-[var(--bg-hover)] disabled:opacity-40"
                        >
                          <Link2 className="h-3.5 w-3.5" />
                          {currentBinding ? "Update Binding" : "Bind Project"}
                        </button>
                        {currentBinding && (
                          <button
                            type="button"
                            disabled={busy}
                            onClick={handleUnbindProject}
                            className="flex items-center gap-1 rounded px-2.5 py-1.5 text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
                          >
                            <Unlink className="h-3.5 w-3.5" /> Unbind
                          </button>
                        )}
                      </div>

                      <div className="flex items-center gap-2">
                        <select
                          aria-label="Backup response scope"
                          value={backupScope}
                          onChange={(e) =>
                            setBackupScope(
                              e.target.value as ResponseExportScopeDto,
                            )
                          }
                          className="rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2 py-1 text-[11px]"
                        >
                          <option value="none">Backup: No responses</option>
                          <option value="saved_examples_only">
                            Backup: Saved examples
                          </option>
                          <option value="all">Backup: All responses</option>
                        </select>
                        <button
                          type="button"
                          disabled={busy || !activeProjectId || !bindProviderId}
                          onClick={handleBackupNow}
                          className="flex items-center gap-1.5 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 font-medium hover:bg-[var(--bg-hover)] disabled:opacity-40"
                        >
                          <Archive className="h-3.5 w-3.5" /> Run Backup
                        </button>
                        <button
                          type="button"
                          disabled={
                            busy ||
                            !currentBinding ||
                            currentProvider?.mode === "backup_only"
                          }
                          onClick={() => handleSyncNow(false)}
                          className="flex items-center gap-1.5 rounded bg-[var(--accent)] px-3.5 py-1.5 font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
                        >
                          <RefreshCw
                            className={`h-3.5 w-3.5 ${busy ? "animate-spin" : ""}`}
                          />
                          Sync Project Now
                        </button>
                      </div>
                    </div>
                  </div>
                )}
              </div>

              {/* Last Sync Report */}
              {lastSyncReport && (
                <div className="rounded border border-emerald-500/30 bg-emerald-500/10 p-3">
                  <div className="mb-2 flex items-center justify-between font-semibold text-emerald-800 dark:text-emerald-200">
                    <span>
                      Synchronization Complete — Project Rev{" "}
                      {lastSyncReport.new_revision} (Global Rev{" "}
                      {lastSyncReport.global_revision})
                    </span>
                  </div>
                  <div className="font-mono-tabular grid grid-cols-3 gap-2 text-[11px] sm:grid-cols-6">
                    <div>Pushed: {lastSyncReport.pushed_entities}</div>
                    <div>Pulled: {lastSyncReport.pulled_entities}</div>
                    <div>Auto-Merged: {lastSyncReport.merged_entities}</div>
                    <div>
                      Tombstones: +{lastSyncReport.tombstones_pushed} / -
                      {lastSyncReport.tombstones_applied}
                    </div>
                    <div>
                      Assets: ↑{lastSyncReport.assets_uploaded} / ↓
                      {lastSyncReport.assets_downloaded}
                    </div>
                    <div
                      className={
                        lastSyncReport.conflicts_detected > 0
                          ? "font-bold text-rose-600 dark:text-rose-400"
                          : ""
                      }
                    >
                      Conflicts: {lastSyncReport.conflicts_detected}
                    </div>
                  </div>
                </div>
              )}

              {/* Last Backup Report */}
              {lastBackupReport && (
                <div className="rounded border border-teal-500/30 bg-teal-500/10 p-3 text-teal-800 dark:text-teal-200">
                  One-way backup written to{" "}
                  <code className="font-mono-tabular">
                    {lastBackupReport.backup_prefix}
                  </code>{" "}
                  ({lastBackupReport.files_written} JSON files,{" "}
                  {lastBackupReport.assets_written} assets). Local SQLite state
                  was not modified.
                </div>
              )}

              {/* Pull Existing Remote Project onto this Workstation */}
              {providers.length > 0 && (
                <div className="rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-3">
                  <div className="mb-2 flex items-center justify-between">
                    <span className="flex items-center gap-1.5 font-semibold">
                      <CloudDownload className="h-3.5 w-3.5 text-[var(--accent)]" />
                      Pull Existing Project from Remote Repository
                    </span>
                    <div className="flex items-center gap-2">
                      <select
                        value={remoteInspectProviderId}
                        onChange={(e) =>
                          setRemoteInspectProviderId(e.target.value)
                        }
                        className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 py-1 text-[11px]"
                      >
                        {providers.map((p) => (
                          <option key={p.id} value={p.id}>
                            {p.name}
                          </option>
                        ))}
                      </select>
                      <button
                        type="button"
                        disabled={busy || !remoteInspectProviderId}
                        onClick={handleInspectRemote}
                        className="rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2.5 py-1 font-medium hover:bg-[var(--bg-hover)] disabled:opacity-40"
                      >
                        List Remote Projects
                      </button>
                    </div>
                  </div>
                  {remoteManifest && (
                    <div className="mt-2 space-y-1.5">
                      <div className="font-mono-tabular text-[11px] text-[var(--text-muted)]">
                        Repository {remoteManifest.repository_id} · Global Rev{" "}
                        {remoteManifest.global_revision} ·{" "}
                        {remoteManifest.projects.length} project(s)
                      </div>
                      {remoteManifest.projects.map((rp) => {
                        const alreadyLocal = tree.projects.some(
                          (p) => p.id === rp.id,
                        );
                        return (
                          <div
                            key={rp.id}
                            className="flex items-center justify-between rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                          >
                            <div>
                              <span className="font-medium">{rp.name}</span>
                              <span className="font-mono-tabular ml-2 text-[10px] text-[var(--text-muted)]">
                                rev {rp.project_revision} · {rp.id}
                              </span>
                            </div>
                            <button
                              type="button"
                              disabled={busy || alreadyLocal}
                              onClick={() =>
                                handlePullRemoteProject(rp.id, rp.name)
                              }
                              className="rounded bg-[var(--accent)] px-2.5 py-1 text-[11px] font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
                            >
                              {alreadyLocal ? "Already Local" : "Pull & Bind"}
                            </button>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              )}
            </div>
          )}

          {/* ============================================================== */}
          {/* TAB 2: STORAGE PROVIDERS                                       */}
          {/* ============================================================== */}
          {tab === "providers" && (
            <div className="space-y-4">
              {/* Configured providers list */}
              {providers.length > 0 && (
                <div className="space-y-2">
                  <h3 className="font-semibold text-[var(--text-secondary)]">
                    Configured Providers
                  </h3>
                  {providers.map((p) => {
                    const health = healthMap[p.id];
                    const badge = health
                      ? lockBadge(health.capabilities.lock_guarantee)
                      : null;
                    return (
                      <div
                        key={p.id}
                        className="rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-3"
                      >
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <div className="flex items-center gap-2">
                            {p.provider_type === "github" ||
                            p.provider_type === "gitlab" ? (
                              <GitBranch className="h-4 w-4 text-[var(--accent)]" />
                            ) : (
                              <HardDrive className="h-4 w-4 text-[var(--accent)]" />
                            )}
                            <span className="font-semibold">{p.name}</span>
                            <span className="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[10px] text-[var(--text-secondary)]">
                              {PROVIDER_KIND_LABELS[p.provider_type]}
                            </span>
                            <span className="rounded border border-[var(--border-subtle)] px-1.5 py-0.5 text-[10px] uppercase">
                              {p.mode.replace("_", " ")}
                            </span>
                            {p.credential_ref && (
                              <span className="flex items-center gap-0.5 text-[10px] text-teal-600 dark:text-teal-400">
                                <Lock className="h-3 w-3" /> OS Keyring
                              </span>
                            )}
                          </div>
                          <div className="flex items-center gap-1.5">
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() => handleTestProvider(p.id)}
                              className="rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 text-[11px] font-medium hover:bg-[var(--bg-hover)]"
                            >
                              Test Connection
                            </button>
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() => handleDeleteProvider(p.id)}
                              className="rounded p-1 text-[var(--text-muted)] hover:bg-rose-500/10 hover:text-[var(--danger)]"
                              title="Delete provider"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </div>
                        </div>

                        {health && (
                          <div className="mt-2 space-y-1.5 border-t border-[var(--border-subtle)] pt-2 text-[11px]">
                            <div className="flex flex-wrap items-center gap-2">
                              {health.ok ? (
                                <span className="flex items-center gap-1 font-medium text-emerald-600 dark:text-emerald-400">
                                  <ShieldCheck className="h-3.5 w-3.5" />{" "}
                                  {health.message}
                                </span>
                              ) : (
                                <span className="flex items-center gap-1 font-medium text-rose-600 dark:text-rose-400">
                                  <ShieldAlert className="h-3.5 w-3.5" />{" "}
                                  {health.message}
                                </span>
                              )}
                              {badge && (
                                <span
                                  className={`rounded border px-1.5 py-0.5 text-[10px] font-medium ${badge.cls}`}
                                >
                                  {badge.label}
                                </span>
                              )}
                              {health.capabilities
                                .supports_atomic_batch_commit && (
                                <span className="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[10px]">
                                  Atomic Git Batch Commits
                                </span>
                              )}
                            </div>
                            <p className="text-[10px] text-[var(--text-muted)]">
                              {health.capabilities.limitation_notes}
                            </p>
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}

              {/* Add Provider Form */}
              <form
                onSubmit={handleSaveProvider}
                className="space-y-3 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-3"
              >
                <h3 className="font-semibold">Add Storage Provider</h3>

                <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                  <label className="block">
                    <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                      Display Name
                    </span>
                    <input
                      value={provName}
                      onChange={(e) => setProvName(e.target.value)}
                      placeholder="e.g. Office NAS / GitHub Team Repo"
                      className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
                    />
                  </label>

                  <label className="block">
                    <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                      Provider Type
                    </span>
                    <select
                      aria-label="Provider type"
                      value={provType}
                      onChange={(e) =>
                        setProvType(e.target.value as ProviderKindDto)
                      }
                      className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                    >
                      <option value="local_fs">Local Filesystem</option>
                      <option value="nas">Local NAS / Network Share</option>
                      <option value="github">GitHub (PAT / Enterprise)</option>
                      <option value="gitlab">
                        GitLab (gitlab.com / Self-Hosted)
                      </option>
                    </select>
                  </label>

                  <label className="block">
                    <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                      Usage Mode
                    </span>
                    <select
                      value={provMode}
                      onChange={(e) =>
                        setProvMode(e.target.value as ProviderModeDto)
                      }
                      className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                    >
                      <option value="sync">Two-Way Sync &amp; Backup</option>
                      <option value="backup_only">
                        Backup Destination Only
                      </option>
                      <option value="manual_only">Manual Export/Import</option>
                    </select>
                  </label>
                </div>

                {(provType === "local_fs" || provType === "nas") && (
                  <label className="block">
                    <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                      {provType === "local_fs"
                        ? "Local Directory Path"
                        : "Mounted NAS / SMB / NFS Path"}
                    </span>
                    <input
                      value={provRootPath}
                      onChange={(e) => setProvRootPath(e.target.value)}
                      placeholder={
                        provType === "local_fs"
                          ? "C:\\ApiOTeam-Sync  or  /home/user/apioteam-sync"
                          : "\\\\NAS\\apioteam-repo  or  /mnt/nas/apioteam"
                      }
                      className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
                    />
                  </label>
                )}

                {provType === "github" && (
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Owner / Organization
                      </span>
                      <input
                        value={provGhOwner}
                        onChange={(e) => setProvGhOwner(e.target.value)}
                        placeholder="octocat"
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Repository Name
                      </span>
                      <input
                        value={provGhRepo}
                        onChange={(e) => setProvGhRepo(e.target.value)}
                        placeholder="api-specs"
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Branch
                      </span>
                      <input
                        value={provGhBranch}
                        onChange={(e) => setProvGhBranch(e.target.value)}
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        API Base URL (GitHub Enterprise optional)
                      </span>
                      <input
                        value={provGhApiUrl}
                        onChange={(e) => setProvGhApiUrl(e.target.value)}
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Subfolder in Repo (optional)
                      </span>
                      <input
                        value={provGhBasePath}
                        onChange={(e) => setProvGhBasePath(e.target.value)}
                        placeholder="apioteam/"
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Personal Access Token (stored in OS Keyring)
                      </span>
                      <input
                        type="password"
                        value={provToken}
                        onChange={(e) => setProvToken(e.target.value)}
                        placeholder="ghp_... / github_pat_..."
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                  </div>
                )}

                {provType === "gitlab" && (
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        GitLab Instance URL
                      </span>
                      <input
                        value={provGlBaseUrl}
                        onChange={(e) => setProvGlBaseUrl(e.target.value)}
                        placeholder="https://gitlab.com"
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Project Path or Numeric ID
                      </span>
                      <input
                        value={provGlProject}
                        onChange={(e) => setProvGlProject(e.target.value)}
                        placeholder="my-group/api-specs"
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Branch
                      </span>
                      <input
                        value={provGlBranch}
                        onChange={(e) => setProvGlBranch(e.target.value)}
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                    <label className="block">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        Subfolder in Repo (optional)
                      </span>
                      <input
                        value={provGlBasePath}
                        onChange={(e) => setProvGlBasePath(e.target.value)}
                        placeholder="apioteam/"
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                    <label className="block sm:col-span-2">
                      <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                        GitLab Personal Access Token (stored in OS Keyring)
                      </span>
                      <input
                        type="password"
                        value={provToken}
                        onChange={(e) => setProvToken(e.target.value)}
                        placeholder="glpat-..."
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1.5"
                      />
                    </label>
                  </div>
                )}

                <div className="flex items-center justify-between pt-1">
                  <label className="flex items-center gap-2 text-[11px] text-[var(--text-secondary)]">
                    <input
                      type="checkbox"
                      checked={provDefault}
                      onChange={(e) => setProvDefault(e.target.checked)}
                    />
                    Set as default storage provider
                  </label>
                  <button
                    type="submit"
                    disabled={busy}
                    className="flex items-center gap-1.5 rounded bg-[var(--accent)] px-3.5 py-1.5 font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
                  >
                    <Plus className="h-3.5 w-3.5" /> Save Storage Provider
                  </button>
                </div>
              </form>
            </div>
          )}

          {/* ============================================================== */}
          {/* TAB 3: CONFLICT RESOLUTION UI                                  */}
          {/* ============================================================== */}
          {tab === "conflicts" && (
            <div className="space-y-3">
              {conflicts.length === 0 ? (
                <div className="rounded border border-dashed border-[var(--border-strong)] p-8 text-center text-[var(--text-secondary)]">
                  <CheckCircle2 className="mx-auto mb-2 h-6 w-6 text-emerald-500" />
                  <p className="font-medium">No unresolved sync conflicts.</p>
                  <p className="mt-1 text-[11px] text-[var(--text-muted)]">
                    ApiOTeam never silently overwrites conflicting modifications
                    — any concurrent edit to the same field will appear here for
                    side-by-side resolution.
                  </p>
                </div>
              ) : (
                <div className="grid grid-cols-1 gap-3 lg:grid-cols-4">
                  {/* Left conflict list */}
                  <div className="space-y-1.5 lg:col-span-1">
                    {conflicts.map((c) => (
                      <button
                        key={c.id}
                        type="button"
                        onClick={() => {
                          setSelectedConflictId(c.id);
                          setShowCustomEditor(false);
                        }}
                        className={`w-full rounded border p-2 text-left text-[11px] ${
                          selectedConflict?.id === c.id
                            ? "border-[var(--accent)] bg-[var(--accent-soft)]"
                            : "border-[var(--border-subtle)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-subtle)]"
                        }`}
                      >
                        <div className="font-semibold capitalize">
                          {c.entity_type} ·{" "}
                          {c.conflict_kind.replace("_", " / ")}
                        </div>
                        <div className="font-mono-tabular truncate text-[10px] text-[var(--text-muted)]">
                          {c.entity_id}
                        </div>
                      </button>
                    ))}
                  </div>

                  {/* Right 3-way comparison & resolution actions */}
                  {selectedConflict && (
                    <div className="space-y-3 lg:col-span-3">
                      <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-[11px]">
                        <div>
                          <strong className="capitalize">
                            {selectedConflict.entity_type} Conflict (
                            {selectedConflict.conflict_kind.replace("_", " vs ")}
                            )
                          </strong>
                          <span className="font-mono-tabular ml-2 text-[var(--text-muted)]">
                            Local rev {selectedConflict.local_revision ?? "—"} ·
                            Remote rev {selectedConflict.remote_revision ?? "—"}
                          </span>
                        </div>
                      </div>

                      <div className="grid grid-cols-1 gap-2 md:grid-cols-3">
                        <div className="flex flex-col rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)]">
                          <div className="border-b border-[var(--border-subtle)] px-2 py-1 text-[10px] font-semibold uppercase text-[var(--text-muted)]">
                            Common Base
                          </div>
                          <pre className="font-mono-tabular max-h-60 overflow-auto p-2 text-[10px] whitespace-pre-wrap">
                            {selectedConflict.base_payload_json ??
                              "(No common base)"}
                          </pre>
                        </div>
                        <div className="flex flex-col rounded border border-sky-500/30 bg-[var(--bg-canvas)]">
                          <div className="border-b border-sky-500/30 bg-sky-500/10 px-2 py-1 text-[10px] font-semibold uppercase text-sky-700 dark:text-sky-300">
                            Local Version
                          </div>
                          <pre className="font-mono-tabular max-h-60 overflow-auto p-2 text-[10px] whitespace-pre-wrap">
                            {selectedConflict.local_payload_json ??
                              "(Deleted locally)"}
                          </pre>
                        </div>
                        <div className="flex flex-col rounded border border-violet-500/30 bg-[var(--bg-canvas)]">
                          <div className="border-b border-violet-500/30 bg-violet-500/10 px-2 py-1 text-[10px] font-semibold uppercase text-violet-700 dark:text-violet-300">
                            Remote Version
                          </div>
                          <pre className="font-mono-tabular max-h-60 overflow-auto p-2 text-[10px] whitespace-pre-wrap">
                            {selectedConflict.remote_payload_json ??
                              "(Deleted remotely)"}
                          </pre>
                        </div>
                      </div>

                      {showCustomEditor && (
                        <div className="space-y-1.5">
                          <span className="block text-[11px] font-medium">
                            Custom Merged JSON Payload:
                          </span>
                          <textarea
                            value={customMergeJson}
                            onChange={(e) => setCustomMergeJson(e.target.value)}
                            rows={10}
                            className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] p-2 text-[11px] outline-none focus:border-[var(--accent)]"
                          />
                          <div className="flex justify-end gap-2">
                            <button
                              type="button"
                              onClick={() => setShowCustomEditor(false)}
                              className="rounded px-2.5 py-1 text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
                            >
                              Cancel
                            </button>
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() =>
                                handleResolveConflict(
                                  selectedConflict.id,
                                  "custom_merged",
                                )
                              }
                              className="rounded bg-[var(--accent)] px-3 py-1 font-medium text-white hover:bg-[var(--accent-hover)]"
                            >
                              Apply Custom Merge
                            </button>
                          </div>
                        </div>
                      )}

                      <div className="flex flex-wrap items-center justify-end gap-2 border-t border-[var(--border-subtle)] pt-2">
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() =>
                            handleResolveConflict(
                              selectedConflict.id,
                              "keep_local",
                            )
                          }
                          className="rounded border border-sky-500/40 bg-sky-500/10 px-3 py-1.5 font-medium text-sky-700 hover:bg-sky-500/20 dark:text-sky-300"
                        >
                          Keep Local
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() =>
                            handleResolveConflict(
                              selectedConflict.id,
                              "keep_remote",
                            )
                          }
                          className="rounded border border-violet-500/40 bg-violet-500/10 px-3 py-1.5 font-medium text-violet-700 hover:bg-violet-500/20 dark:text-violet-300"
                        >
                          Keep Remote
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => {
                            setCustomMergeJson(
                              selectedConflict.local_payload_json ??
                                selectedConflict.remote_payload_json ??
                                "{}",
                            );
                            setShowCustomEditor(true);
                          }}
                          className="rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 font-medium hover:bg-[var(--bg-hover)]"
                        >
                          Custom Merge...
                        </button>
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() =>
                            handleResolveConflict(
                              selectedConflict.id,
                              "keep_both",
                            )
                          }
                          className="rounded bg-[var(--accent)] px-3 py-1.5 font-medium text-white hover:bg-[var(--accent-hover)]"
                        >
                          Keep Both (Conflict Copy)
                        </button>
                      </div>
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
