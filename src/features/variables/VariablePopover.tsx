import { useState } from "react";
import { Lock, Save, Trash2, X } from "lucide-react";
import { api, isTauriRuntime } from "../../ipc/commands";
import type { EffectiveVariableDto } from "../../ipc/types";

interface VariablePopoverProps {
  variableName: string;
  existing: EffectiveVariableDto | undefined;
  projectId: string;
  collectionId: string;
  anchorX: number;
  anchorY: number;
  onUpdated: () => void;
  onClose: () => void;
}

export function VariablePopover({
  variableName,
  existing,
  projectId,
  collectionId,
  anchorX,
  anchorY,
  onUpdated,
  onClose,
}: VariablePopoverProps) {
  const [scope, setScope] = useState<"collection" | "project">(
    existing?.scope ?? "collection",
  );
  const [value, setValue] = useState(
    existing && !existing.is_secret ? existing.value ?? "" : "",
  );
  const [isSecret, setIsSecret] = useState(existing?.is_secret ?? false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const entityId = scope === "collection" ? collectionId : projectId;

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!isTauriRuntime()) return;
    setSaving(true);
    setError(null);
    try {
      await api.upsertInlineVariable(
        scope,
        entityId,
        variableName,
        value,
        isSecret,
      );
      onUpdated();
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async () => {
    if (!existing || !isTauriRuntime()) return;
    setSaving(true);
    try {
      const targetId = existing.scope === "collection" ? collectionId : projectId;
      await api.deleteInlineVariable(existing.scope, targetId, variableName);
      onUpdated();
      onClose();
    } catch (err) {
      setError(String(err));
    } finally {
      setSaving(false);
    }
  };

  // Keep popover comfortably within viewport
  const left = Math.min(Math.max(12, anchorX - 140), window.innerWidth - 332);
  const top = Math.min(Math.max(12, anchorY + 10), window.innerHeight - 250);

  return (
    <>
      <div className="fixed inset-0 z-40" onClick={onClose} />
      <div
        role="dialog"
        aria-label={`Edit variable ${variableName}`}
        style={{ left, top }}
        className="fixed z-50 w-80 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] p-3 text-xs shadow-2xl"
      >
        <div className="mb-2 flex items-center justify-between">
          <div className="flex items-center gap-1.5">
            <code className="font-mono-tabular rounded bg-[var(--accent-soft)] px-1.5 py-0.5 font-semibold text-[var(--accent-text)]">
              {`{{${variableName}}}`}
            </code>
            {existing?.overrides_project && (
              <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-600 dark:text-amber-400">
                Overrides Project
              </span>
            )}
            {!existing && (
              <span className="rounded bg-rose-500/15 px-1.5 py-0.5 text-[10px] font-medium text-[var(--danger)]">
                Unresolved
              </span>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded p-0.5 hover:bg-[var(--bg-subtle)]"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>

        {error && (
          <div className="mb-2 rounded border border-rose-500/40 bg-rose-500/10 p-1.5 text-[11px] text-[var(--danger)]">
            {error}
          </div>
        )}

        <form onSubmit={handleSave} className="space-y-2.5">
          <div className="flex items-center gap-2">
            <span className="text-[11px] text-[var(--text-secondary)]">
              Scope:
            </span>
            <label className="flex items-center gap-1">
              <input
                type="radio"
                checked={scope === "collection"}
                onChange={() => setScope("collection")}
              />
              <span>Collection</span>
            </label>
            <label className="flex items-center gap-1">
              <input
                type="radio"
                checked={scope === "project"}
                onChange={() => setScope("project")}
              />
              <span>Project</span>
            </label>
          </div>

          <input
            autoFocus
            type={isSecret ? "password" : "text"}
            value={value}
            onChange={(e) => setValue(e.target.value)}
            placeholder={
              isSecret && existing?.has_secret
                ? "Stored in OS Keyring (enter to replace)"
                : "Enter value..."
            }
            className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2 py-1.5 text-xs outline-none focus:border-[var(--accent)]"
          />

          <label className="flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)]">
            <input
              type="checkbox"
              checked={isSecret}
              onChange={(e) => setIsSecret(e.target.checked)}
            />
            <Lock className="h-3 w-3 text-amber-500" />
            <span>Store as Secret in OS Credential Store</span>
          </label>

          <div className="flex items-center justify-between pt-1">
            {existing ? (
              <button
                type="button"
                disabled={saving}
                onClick={handleDelete}
                className="flex items-center gap-1 rounded px-2 py-1 text-[var(--danger)] hover:bg-rose-500/10"
              >
                <Trash2 className="h-3.5 w-3.5" /> Delete
              </button>
            ) : (
              <span />
            )}
            <button
              type="submit"
              disabled={saving}
              className="flex items-center gap-1 rounded bg-[var(--accent)] px-3 py-1 font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
            >
              <Save className="h-3.5 w-3.5" />{" "}
              {existing ? "Update" : "Create Variable"}
            </button>
          </div>
        </form>
      </div>
    </>
  );
}

/**
 * Extracts unique `{{variable_name}}` tokens from a text input so we can display clickable
 * hover/edit pills right below URL, Header, or Param fields without breaking native input UX.
 */
export function extractVariableNames(input: string): string[] {
  const re = /(?<!\\)\{\{\s*([^{}\s][^{}]*?)\s*\}\}/g;
  const found: string[] = [];
  let m: RegExpExecArray | null;
  while ((m = re.exec(input)) !== null) {
    const name = m[1].trim();
    if (name && !found.includes(name)) found.push(name);
  }
  return found;
}
