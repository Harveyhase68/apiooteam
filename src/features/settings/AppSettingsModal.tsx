import { useState } from "react";
import {
  CheckCircle2,
  Database,
  Keyboard,
  Palette,
  RotateCcw,
  X,
} from "lucide-react";
import { formatKeyboardEvent } from "../../app/shortcuts";
import { api, isTauriRuntime } from "../../ipc/commands";
import {
  DEFAULT_SHORTCUTS,
  type AppInfo,
  type KeyboardShortcuts,
  type ThemePreference,
} from "../../ipc/types";

interface AppSettingsModalProps {
  appInfo: AppInfo | null;
  theme: ThemePreference;
  shortcuts: KeyboardShortcuts;
  onChangeTheme: (theme: ThemePreference) => void;
  onSaveShortcuts: (shortcuts: KeyboardShortcuts) => void;
  onDatabaseRelocated: (info: AppInfo, summary: string) => void;
  onClose: () => void;
}

type SettingsTab = "storage" | "appearance" | "shortcuts";

const SHORTCUT_LABELS: { key: keyof KeyboardShortcuts; label: string }[] = [
  { key: "new_project", label: "New Project" },
  { key: "new_collection", label: "New Collection" },
  { key: "new_request", label: "New Request" },
  { key: "save", label: "Save / Commit (SQLite)" },
  { key: "save_as", label: "Save As..." },
  { key: "next_tab", label: "Next Tab" },
  { key: "prev_tab", label: "Previous Tab" },
  { key: "close_tab", label: "Close Tab" },
  { key: "send_request", label: "Send Request" },
  { key: "undo", label: "Undo" },
  { key: "redo", label: "Redo" },
  { key: "toggle_history", label: "Toggle Response History" },
  { key: "open_settings", label: "Open Settings" },
];

export function AppSettingsModal({
  appInfo,
  theme,
  shortcuts,
  onChangeTheme,
  onSaveShortcuts,
  onDatabaseRelocated,
  onClose,
}: AppSettingsModalProps) {
  const [activeTab, setActiveTab] = useState<SettingsTab>("storage");
  const [newDbPath, setNewDbPath] = useState(appInfo?.database_path ?? "");
  const [deleteOld, setDeleteOld] = useState(false);
  const [relocating, setRelocating] = useState(false);
  const [storageMsg, setStorageMsg] = useState<string | null>(null);
  const [storageErr, setStorageErr] = useState<string | null>(null);

  const [draftShortcuts, setDraftShortcuts] =
    useState<KeyboardShortcuts>(shortcuts);
  const [recordingKey, setRecordingKey] = useState<
    keyof KeyboardShortcuts | null
  >(null);

  const handleRelocate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!isTauriRuntime()) return;
    setRelocating(true);
    setStorageErr(null);
    setStorageMsg(null);
    try {
      const report = await api.relocateDatabase(newDbPath, deleteOld);
      const updatedInfo = await api.getAppInfo();
      const summary = `Relocated SQLite DB to ${report.new_path} (verified ${report.verified_projects} projects, ${report.verified_collections} collections, ${report.verified_requests} requests, ${report.verified_blobs} blobs).`;
      setStorageMsg(summary);
      onDatabaseRelocated(updatedInfo, summary);
    } catch (err) {
      setStorageErr(String(err));
    } finally {
      setRelocating(false);
    }
  };

  const handleCheckpoint = async () => {
    if (!isTauriRuntime()) return;
    setStorageErr(null);
    try {
      await api.checkpointDatabase();
      setStorageMsg("SQLite WAL checkpoint completed cleanly.");
    } catch (err) {
      setStorageErr(String(err));
    }
  };

  const handleRecordKeyDown = (
    key: keyof KeyboardShortcuts,
    e: React.KeyboardEvent,
  ) => {
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      setRecordingKey(null);
      return;
    }
    const combo = formatKeyboardEvent(e.nativeEvent);
    if (!combo) return;
    const next = { ...draftShortcuts, [key]: combo };
    setDraftShortcuts(next);
    onSaveShortcuts(next);
    setRecordingKey(null);
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Application Settings"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
    >
      <div className="flex h-[540px] w-full max-w-2xl flex-col rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-2xl">
        <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-4 py-3">
          <h2 className="text-sm font-semibold">Application Settings</h2>
          <button
            type="button"
            aria-label="Close settings"
            onClick={onClose}
            className="rounded p-1 hover:bg-[var(--bg-subtle)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex min-h-0 flex-1 overflow-hidden">
          {/* Left Navigation */}
          <nav className="w-44 shrink-0 space-y-1 border-r border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-2 text-xs">
            <button
              type="button"
              onClick={() => setActiveTab("storage")}
              className={`flex w-full items-center gap-2 rounded px-2.5 py-2 text-left font-medium ${
                activeTab === "storage"
                  ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                  : "text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              }`}
            >
              <Database className="h-3.5 w-3.5" /> Storage &amp; Sync
            </button>
            <button
              type="button"
              onClick={() => setActiveTab("appearance")}
              className={`flex w-full items-center gap-2 rounded px-2.5 py-2 text-left font-medium ${
                activeTab === "appearance"
                  ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                  : "text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              }`}
            >
              <Palette className="h-3.5 w-3.5" /> Appearance
            </button>
            <button
              type="button"
              onClick={() => setActiveTab("shortcuts")}
              className={`flex w-full items-center gap-2 rounded px-2.5 py-2 text-left font-medium ${
                activeTab === "shortcuts"
                  ? "bg-[var(--accent-soft)] text-[var(--accent-text)]"
                  : "text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              }`}
            >
              <Keyboard className="h-3.5 w-3.5" /> Shortcuts
            </button>
          </nav>

          {/* Right Panel */}
          <div className="flex-1 overflow-y-auto p-4 text-xs">
            {activeTab === "storage" && (
              <div className="space-y-4">
                <div>
                  <h3 className="font-semibold text-[var(--text-primary)]">
                    Local SQLite Database
                  </h3>
                  <p className="mt-1 text-[11px] text-[var(--text-muted)]">
                    All projects, collections, requests, drafts, and binary
                    payloads are persisted locally inside this SQLite WAL
                    database. Relocating uses SQLite <code>VACUUM INTO</code>{" "}
                    with automatic integrity verification so no data is lost.
                  </p>
                </div>

                <div className="rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-3">
                  <div className="text-[11px] text-[var(--text-muted)]">
                    Active Database Path
                  </div>
                  <div className="font-mono-tabular mt-1 break-all font-medium">
                    {appInfo?.database_path ?? "Desktop SQLite runtime"}
                  </div>
                  <div className="mt-2 flex items-center gap-2 text-[11px] text-[var(--text-muted)]">
                    <span>
                      Mode: {appInfo?.is_portable ? "Portable" : "Standard OS"}
                    </span>
                    <span>·</span>
                    <span className="font-mono-tabular">
                      Client ID: {appInfo?.client_id ?? "—"}
                    </span>
                  </div>
                </div>

                <form onSubmit={handleRelocate} className="space-y-3">
                  <label className="block">
                    <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                      Relocate Database To New File Path
                    </span>
                    <input
                      value={newDbPath}
                      onChange={(e) => setNewDbPath(e.target.value)}
                      placeholder="/path/to/new/apioteam.db"
                      className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
                    />
                  </label>

                  <label className="flex items-center gap-2">
                    <input
                      type="checkbox"
                      checked={deleteOld}
                      onChange={(e) => setDeleteOld(e.target.checked)}
                    />
                    <span className="text-[var(--text-secondary)]">
                      Remove old database file after integrity verification
                    </span>
                  </label>

                  <div className="flex items-center gap-2">
                    <button
                      type="submit"
                      disabled={
                        relocating ||
                        !newDbPath.trim() ||
                        newDbPath.trim() === appInfo?.database_path
                      }
                      className="rounded bg-[var(--accent)] px-3 py-1.5 font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
                    >
                      {relocating ? "Relocating..." : "Relocate Database"}
                    </button>
                    <button
                      type="button"
                      onClick={handleCheckpoint}
                      className="rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 hover:bg-[var(--bg-hover)]"
                    >
                      Flush WAL Checkpoint
                    </button>
                  </div>
                </form>

                {storageMsg && (
                  <div className="flex items-start gap-2 rounded border border-teal-500/40 bg-teal-500/10 p-2.5 text-teal-700 dark:text-teal-300">
                    <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0" />
                    <span>{storageMsg}</span>
                  </div>
                )}
                {storageErr && (
                  <div className="rounded border border-rose-500/40 bg-rose-500/10 p-2.5 text-[var(--danger)]">
                    {storageErr}
                  </div>
                )}

                <div className="rounded border border-dashed border-[var(--border-strong)] p-3 text-[11px] text-[var(--text-muted)]">
                  <strong>Storage Providers &amp; Sync (Phase 6 &amp; 7):</strong>{" "}
                  Local Filesystem, NAS, GitHub, GitLab, Google Drive, OneDrive,
                  iCloud Drive, and Dropbox configuration will be added here
                  once the repository format and sync engine land.
                </div>
              </div>
            )}

            {activeTab === "appearance" && (
              <div className="space-y-4">
                <h3 className="font-semibold text-[var(--text-primary)]">
                  Theme Preference
                </h3>
                <div className="grid grid-cols-3 gap-3">
                  {(["light", "dark", "system"] as ThemePreference[]).map(
                    (opt) => (
                      <button
                        key={opt}
                        type="button"
                        onClick={() => onChangeTheme(opt)}
                        className={`rounded-md border p-3 text-left capitalize transition-colors ${
                          theme === opt
                            ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent-text)] font-semibold"
                            : "border-[var(--border-subtle)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-subtle)]"
                        }`}
                      >
                        <div>{opt}</div>
                        <div className="mt-1 text-[11px] font-normal text-[var(--text-muted)]">
                          {opt === "system"
                            ? "Match OS setting"
                            : opt === "dark"
                              ? "Low-glare Slate Dark"
                              : "Crisp Daylight"}
                        </div>
                      </button>
                    ),
                  )}
                </div>
              </div>
            )}

            {activeTab === "shortcuts" && (
              <div className="space-y-3">
                <div className="flex items-center justify-between">
                  <div>
                    <h3 className="font-semibold text-[var(--text-primary)]">
                      Keyboard Shortcuts
                    </h3>
                    <p className="text-[11px] text-[var(--text-muted)]">
                      Click any shortcut button and press your desired key
                      combination. Press Esc to cancel.
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      setDraftShortcuts(DEFAULT_SHORTCUTS);
                      onSaveShortcuts(DEFAULT_SHORTCUTS);
                    }}
                    className="flex items-center gap-1 rounded border border-[var(--border-subtle)] px-2.5 py-1 hover:bg-[var(--bg-subtle)]"
                  >
                    <RotateCcw className="h-3 w-3" /> Reset Defaults
                  </button>
                </div>

                <div className="divide-y divide-[var(--border-subtle)] rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)]">
                  {SHORTCUT_LABELS.map(({ key, label }) => {
                    const isRecording = recordingKey === key;
                    return (
                      <div
                        key={key}
                        className="flex items-center justify-between px-3 py-2"
                      >
                        <span>{label}</span>
                        <button
                          type="button"
                          onClick={() => setRecordingKey(key)}
                          onKeyDown={(e) => {
                            if (isRecording) handleRecordKeyDown(key, e);
                          }}
                          className={`font-mono-tabular min-w-28 rounded border px-2.5 py-1 text-center text-[11px] ${
                            isRecording
                              ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent-text)]"
                              : "border-[var(--border-strong)] bg-[var(--bg-surface)] hover:bg-[var(--bg-subtle)]"
                          }`}
                        >
                          {isRecording
                            ? "Press keys..."
                            : draftShortcuts[key]}
                        </button>
                      </div>
                    );
                  })}
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
