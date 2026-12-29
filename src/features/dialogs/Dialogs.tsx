import { useState } from "react";
import { AlertTriangle, Copy, Trash2, X } from "lucide-react";
import type { TreeOverview, UncommittedDraftSummary } from "../../ipc/types";

interface SaveAsModalProps {
  tree: TreeOverview;
  initialName: string;
  initialCollectionId: string;
  onConfirm: (targetCollectionId: string, newName: string) => void;
  onCancel: () => void;
}

export function SaveAsModal({
  tree,
  initialName,
  initialCollectionId,
  onConfirm,
  onCancel,
}: SaveAsModalProps) {
  const [name, setName] = useState(`${initialName} (Copy)`);
  const [collectionId, setCollectionId] = useState(initialCollectionId);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed || !collectionId) return;
    onConfirm(collectionId, trimmed);
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Save Request As"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
    >
      <div className="w-full max-w-md rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-2xl">
        <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-4 py-3">
          <h2 className="flex items-center gap-2 text-sm font-semibold">
            <Copy className="h-4 w-4 text-[var(--accent)]" /> Save Request As...
          </h2>
          <button
            type="button"
            onClick={onCancel}
            className="rounded p-1 hover:bg-[var(--bg-subtle)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="space-y-4 p-4">
          <label className="block text-xs">
            <span className="mb-1 block font-medium text-[var(--text-secondary)]">
              New Request Name
            </span>
            <input
              autoFocus
              value={name}
              onChange={(e) => setName(e.target.value)}
              className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-xs outline-none focus:border-[var(--accent)]"
            />
          </label>

          <label className="block text-xs">
            <span className="mb-1 block font-medium text-[var(--text-secondary)]">
              Target Collection
            </span>
            <select
              value={collectionId}
              onChange={(e) => setCollectionId(e.target.value)}
              className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-xs outline-none focus:border-[var(--accent)]"
            >
              {tree.projects.map((p) => (
                <optgroup key={p.id} label={p.name}>
                  {p.collections.map((c) => (
                    <option key={c.id} value={c.id}>
                      {c.name}
                    </option>
                  ))}
                </optgroup>
              ))}
            </select>
          </label>

          <p className="text-[11px] text-[var(--text-muted)]">
            Creates an independent copy with a new permanent UUIDv7 and saves it
            directly to SQLite.
          </p>

          <div className="flex justify-end gap-2 pt-1">
            <button
              type="button"
              onClick={onCancel}
              className="rounded border border-[var(--border-subtle)] px-3 py-1.5 text-xs hover:bg-[var(--bg-subtle)]"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={!name.trim() || !collectionId}
              className="rounded bg-[var(--accent)] px-3 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
            >
              Save Copy
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}

interface UnsavedChangesModalProps {
  title: string;
  drafts: UncommittedDraftSummary[];
  onSaveAndContinue: () => void;
  onKeepDraftsAndContinue: () => void;
  onDiscardAndContinue: () => void;
  onCancel: () => void;
}

export function UnsavedChangesModal({
  title,
  drafts,
  onSaveAndContinue,
  onKeepDraftsAndContinue,
  onDiscardAndContinue,
  onCancel,
}: UnsavedChangesModalProps) {
  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Uncommitted Changes"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
    >
      <div className="w-full max-w-lg rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-2xl">
        <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-4 py-3">
          <h2 className="flex items-center gap-2 text-sm font-semibold">
            <AlertTriangle className="h-4 w-4 text-amber-500" /> {title}
          </h2>
          <button
            type="button"
            onClick={onCancel}
            className="rounded p-1 hover:bg-[var(--bg-subtle)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-3 p-4 text-xs">
          <p className="text-[var(--text-secondary)]">
            The following item(s) have auto-persisted local draft edits that
            have not been explicitly committed (<kbd>Ctrl+S</kbd>) yet:
          </p>

          <ul className="max-h-36 space-y-1 overflow-y-auto rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-2">
            {drafts.map((d) => (
              <li
                key={d.entity_id}
                className="flex items-center justify-between text-xs"
              >
                <span className="font-medium">{d.name}</span>
                <span className="text-[11px] text-[var(--text-muted)]">
                  {d.project_name}
                </span>
              </li>
            ))}
          </ul>

          <div className="flex flex-wrap items-center justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={onCancel}
              className="rounded border border-[var(--border-subtle)] px-3 py-1.5 text-xs hover:bg-[var(--bg-subtle)]"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={onDiscardAndContinue}
              className="rounded border border-rose-500/40 px-3 py-1.5 text-xs text-[var(--danger)] hover:bg-rose-500/10"
            >
              Discard Draft
            </button>
            <button
              type="button"
              onClick={onKeepDraftsAndContinue}
              className="rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-3 py-1.5 text-xs font-medium hover:bg-[var(--bg-hover)]"
            >
              Keep Draft for Later
            </button>
            <button
              type="button"
              onClick={onSaveAndContinue}
              className="rounded bg-[var(--accent)] px-3 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)]"
            >
              Save &amp; Commit
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

interface ConfirmDeleteModalProps {
  kind: "project" | "collection" | "request";
  name: string;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmDeleteModal({
  kind,
  name,
  onConfirm,
  onCancel,
}: ConfirmDeleteModalProps) {
  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={`Delete ${kind}`}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
    >
      <div className="w-full max-w-md rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-2xl">
        <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-4 py-3">
          <h2 className="flex items-center gap-2 text-sm font-semibold text-[var(--danger)]">
            <Trash2 className="h-4 w-4" /> Delete {kind}
          </h2>
          <button
            type="button"
            onClick={onCancel}
            className="rounded p-1 hover:bg-[var(--bg-subtle)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-3 p-4 text-xs">
          <p>
            Permanently delete <strong>{name}</strong>
            {kind === "project"
              ? " along with all its collections and requests"
              : kind === "collection"
                ? " along with all its requests"
                : ""}
            ?
          </p>
          <p className="text-[11px] text-[var(--text-muted)]">
            Items that have never been synced are removed cleanly locally
            without creating remote tombstones. Previously synced items record a
            tombstone for offline teammates.
          </p>

          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={onCancel}
              className="rounded border border-[var(--border-subtle)] px-3 py-1.5 text-xs hover:bg-[var(--bg-subtle)]"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={onConfirm}
              className="rounded bg-rose-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-rose-700"
            >
              Delete
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
