import { useEffect, useState } from "react";
import { KeyRound, Lock, Plus, Save, Trash2, X } from "lucide-react";
import { api, isTauriRuntime } from "../../ipc/commands";
import type {
  CollectionEntity,
  ProjectEntity,
  SecretScope,
  VariableDto,
} from "../../ipc/types";

interface EntitySettingsModalProps {
  kind: "project" | "collection";
  entityId: string;
  onSaved: (message: string) => void;
  onClose: () => void;
}

function generateTempId(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `var-${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

export function EntitySettingsModal({
  kind,
  entityId,
  onSaved,
  onClose,
}: EntitySettingsModalProps) {
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [project, setProject] = useState<ProjectEntity | null>(null);
  const [collection, setCollection] = useState<CollectionEntity | null>(null);
  const [parentProjectVarNames, setParentProjectVarNames] = useState<Set<string>>(
    new Set(),
  );
  // Pending secret values typed in this modal (stored straight to OS Keyring on Save)
  const [pendingSecrets, setPendingSecrets] = useState<Record<string, string>>(
    {},
  );
  const [storedSecretStatus, setStoredSecretStatus] = useState<
    Record<string, boolean>
  >({});

  useEffect(() => {
    if (!isTauriRuntime()) {
      setLoading(false);
      return;
    }
    let active = true;
    (async () => {
      try {
        if (kind === "project") {
          const p = await api.getProject(entityId);
          if (!active) return;
          setProject(p);
          const status: Record<string, boolean> = {};
          for (const v of p.variables) {
            if (v.is_secret && v.secret_ref) {
              status[v.id] = await api
                .hasSecretValue(v.secret_ref)
                .catch(() => false);
            }
          }
          if (active) setStoredSecretStatus(status);
        } else {
          const c = await api.getCollection(entityId);
          const parent = await api.getProject(c.project_id);
          if (!active) return;
          setCollection(c);
          setParentProjectVarNames(
            new Set(
              parent.variables
                .filter((v) => v.enabled)
                .map((v) => v.name),
            ),
          );
          const status: Record<string, boolean> = {};
          for (const v of c.variables) {
            if (v.is_secret && v.secret_ref) {
              status[v.id] = await api
                .hasSecretValue(v.secret_ref)
                .catch(() => false);
            }
          }
          if (active) setStoredSecretStatus(status);
        }
      } catch (err) {
        if (active) setError(String(err));
      } finally {
        if (active) setLoading(false);
      }
    })();
    return () => {
      active = false;
    };
  }, [kind, entityId]);

  const entity = kind === "project" ? project : collection;
  const scope: SecretScope =
    kind === "project" ? "project_variable" : "collection_variable";

  const updateVariables = (updater: (vars: VariableDto[]) => VariableDto[]) => {
    if (kind === "project" && project) {
      setProject({ ...project, variables: updater(project.variables) });
    } else if (kind === "collection" && collection) {
      setCollection({ ...collection, variables: updater(collection.variables) });
    }
  };

  const handleAddVariable = () => {
    const id = generateTempId();
    updateVariables((vars) => [
      ...vars,
      {
        id,
        name: "",
        enabled: true,
        is_secret: false,
        value: "",
        secret_ref: null,
        description: null,
      },
    ]);
  };

  const handleToggleSecret = (variable: VariableDto, isSecret: boolean) => {
    const secretRef = isSecret
      ? {
          scope,
          key: `var:${entityId}:${variable.id}`,
        }
      : null;

    if (isSecret && variable.value) {
      setPendingSecrets((prev) => ({ ...prev, [variable.id]: variable.value ?? "" }));
    }

    updateVariables((vars) =>
      vars.map((v) =>
        v.id === variable.id
          ? {
              ...v,
              is_secret: isSecret,
              value: isSecret ? null : (pendingSecrets[v.id] ?? ""),
              secret_ref: secretRef,
            }
          : v,
      ),
    );
  };

  const handleSave = async () => {
    if (!entity || !isTauriRuntime()) return;
    setError(null);
    try {
      // Persist any newly entered secret values directly into OS Keyring (never SQLite)
      for (const v of entity.variables) {
        if (v.is_secret && v.secret_ref) {
          const typed = pendingSecrets[v.id];
          if (typed !== undefined && typed.length > 0) {
            await api.setSecretValue(v.secret_ref, typed);
          }
        }
      }

      if (kind === "project" && project) {
        const cleaned = {
          ...project,
          variables: project.variables.filter((v) => v.name.trim().length > 0),
        };
        const updated = await api.updateProject(cleaned);
        onSaved(`Saved project "${updated.name}" (rev ${updated.revision}).`);
      } else if (kind === "collection" && collection) {
        const cleaned = {
          ...collection,
          variables: collection.variables.filter((v) => v.name.trim().length > 0),
        };
        const updated = await api.updateCollection(cleaned);
        onSaved(`Saved collection "${updated.name}" (rev ${updated.revision}).`);
      }
      onClose();
    } catch (err) {
      setError(String(err));
    }
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={`${kind} settings and variables`}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
    >
      <div className="flex max-h-[85vh] w-full max-w-2xl flex-col rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] shadow-2xl">
        <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-4 py-3">
          <div>
            <h2 className="text-sm font-semibold capitalize">
              {kind} Settings &amp; Variables
            </h2>
            {entity && (
              <p className="font-mono-tabular text-[11px] text-[var(--text-muted)]">
                UUIDv7: {entity.id} · rev {entity.revision}
              </p>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded p-1 hover:bg-[var(--bg-subtle)]"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 space-y-5 overflow-y-auto p-4 text-xs">
          {loading ? (
            <p className="text-[var(--text-muted)]">Loading...</p>
          ) : !entity ? (
            <p className="text-[var(--danger)]">{error ?? "Entity not found."}</p>
          ) : (
            <>
              {error && (
                <div className="rounded border border-rose-500/40 bg-rose-500/10 p-2.5 text-[var(--danger)]">
                  {error}
                </div>
              )}

              {/* Metadata */}
              <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label className="block">
                  <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                    Name
                  </span>
                  <input
                    value={entity.name}
                    onChange={(e) => {
                      if (kind === "project" && project) {
                        setProject({ ...project, name: e.target.value });
                      } else if (kind === "collection" && collection) {
                        setCollection({ ...collection, name: e.target.value });
                      }
                    }}
                    className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
                  />
                </label>

                <label className="block">
                  <span className="mb-1 block font-medium text-[var(--text-secondary)]">
                    Description
                  </span>
                  <input
                    value={entity.description}
                    onChange={(e) => {
                      if (kind === "project" && project) {
                        setProject({ ...project, description: e.target.value });
                      } else if (kind === "collection" && collection) {
                        setCollection({
                          ...collection,
                          description: e.target.value,
                        });
                      }
                    }}
                    placeholder="Optional description..."
                    className="w-full rounded border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-2.5 py-1.5 outline-none focus:border-[var(--accent)]"
                  />
                </label>
              </div>

              {/* Project-level HTTP / TLS Defaults */}
              {kind === "project" && project && (
                <div className="rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-3">
                  <h3 className="mb-2.5 font-semibold text-[var(--text-primary)]">
                    Project Network &amp; TLS Defaults
                  </h3>
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                    <label className="block">
                      <span className="mb-1 block text-[11px] text-[var(--text-secondary)]">
                        Default Timeout (ms)
                      </span>
                      <input
                        type="number"
                        min={0}
                        value={project.settings.default_timeout_ms ?? ""}
                        placeholder="30000"
                        onChange={(e) =>
                          setProject({
                            ...project,
                            settings: {
                              ...project.settings,
                              default_timeout_ms: e.target.value
                                ? Number(e.target.value)
                                : null,
                            },
                          })
                        }
                        className="font-mono-tabular w-full rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2.5 py-1 outline-none focus:border-[var(--accent)]"
                      />
                    </label>

                    <label className="flex items-center gap-2 self-end pb-1">
                      <input
                        type="checkbox"
                        checked={project.settings.tls.verify_certificates}
                        onChange={(e) =>
                          setProject({
                            ...project,
                            settings: {
                              ...project.settings,
                              tls: {
                                ...project.settings.tls,
                                verify_certificates: e.target.checked,
                              },
                            },
                          })
                        }
                      />
                      <span>Verify TLS certificates (recommended)</span>
                    </label>
                  </div>
                </div>
              )}

              {/* Variables Section */}
              <div>
                <div className="mb-2 flex items-center justify-between">
                  <div>
                    <h3 className="font-semibold text-[var(--text-primary)]">
                      {kind === "project"
                        ? "Project Variables"
                        : "Collection Variables"}
                    </h3>
                    <p className="text-[11px] text-[var(--text-muted)]">
                      Use{" "}
                      <code className="font-mono-tabular">
                        {"{{variable_name}}"}
                      </code>{" "}
                      in URLs, params, headers, auth, and bodies.{" "}
                      {kind === "collection"
                        ? "Collection variables override Project variables with the same name."
                        : "Secret variables are stored exclusively in the OS Credential Store and never exported."}
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={handleAddVariable}
                    className="flex shrink-0 items-center gap-1 rounded border border-[var(--border-strong)] bg-[var(--bg-subtle)] px-2.5 py-1 font-medium hover:bg-[var(--bg-hover)]"
                  >
                    <Plus className="h-3.5 w-3.5" /> Add Variable
                  </button>
                </div>

                <div className="space-y-1.5 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-2">
                  {entity.variables.length === 0 ? (
                    <div className="py-5 text-center text-[11px] text-[var(--text-muted)]">
                      No variables defined yet.
                    </div>
                  ) : (
                    entity.variables.map((v) => {
                      const overridesParent =
                        kind === "collection" &&
                        v.name.trim().length > 0 &&
                        parentProjectVarNames.has(v.name.trim());
                      return (
                        <div
                          key={v.id}
                          className="flex items-center gap-2 rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2 py-1.5"
                        >
                          <input
                            type="checkbox"
                            title="Enabled"
                            checked={v.enabled}
                            onChange={(e) =>
                              updateVariables((vars) =>
                                vars.map((item) =>
                                  item.id === v.id
                                    ? { ...item, enabled: e.target.checked }
                                    : item,
                                ),
                              )
                            }
                          />

                          <input
                            value={v.name}
                            placeholder="variable_name"
                            onChange={(e) =>
                              updateVariables((vars) =>
                                vars.map((item) =>
                                  item.id === v.id
                                    ? { ...item, name: e.target.value }
                                    : item,
                                ),
                              )
                            }
                            className="font-mono-tabular w-40 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 outline-none focus:border-[var(--accent)]"
                          />

                          {v.is_secret ? (
                            <div className="flex flex-1 items-center gap-1.5">
                              <KeyRound className="h-3.5 w-3.5 shrink-0 text-amber-500" />
                              <input
                                type="password"
                                value={pendingSecrets[v.id] ?? ""}
                                placeholder={
                                  storedSecretStatus[v.id]
                                    ? "Stored in OS Keyring (enter to replace)"
                                    : "Enter secret value (OS Keyring)..."
                                }
                                onChange={(e) =>
                                  setPendingSecrets((prev) => ({
                                    ...prev,
                                    [v.id]: e.target.value,
                                  }))
                                }
                                className="font-mono-tabular flex-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 outline-none focus:border-[var(--accent)]"
                              />
                            </div>
                          ) : (
                            <input
                              value={v.value ?? ""}
                              placeholder="value"
                              onChange={(e) =>
                                updateVariables((vars) =>
                                  vars.map((item) =>
                                    item.id === v.id
                                      ? { ...item, value: e.target.value }
                                      : item,
                                  ),
                                )
                              }
                              className="font-mono-tabular flex-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2 py-1 outline-none focus:border-[var(--accent)]"
                            />
                          )}

                          {overridesParent && (
                            <span
                              title="Overrides Project variable of the same name"
                              className="rounded bg-[var(--accent-soft)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--accent-text)]"
                            >
                              Override
                            </span>
                          )}

                          <button
                            type="button"
                            title={
                              v.is_secret
                                ? "Secret (OS Keyring) — click to make plain"
                                : "Plaintext — click to mark as Secret"
                            }
                            onClick={() => handleToggleSecret(v, !v.is_secret)}
                            className={`rounded p-1 ${
                              v.is_secret
                                ? "bg-amber-500/15 text-amber-600 dark:text-amber-400"
                                : "text-[var(--text-muted)] hover:bg-[var(--bg-subtle)]"
                            }`}
                          >
                            <Lock className="h-3.5 w-3.5" />
                          </button>

                          <button
                            type="button"
                            title="Delete variable"
                            onClick={() => {
                              if (v.is_secret && v.secret_ref && isTauriRuntime()) {
                                api.deleteSecretValue(v.secret_ref).catch(() => {});
                              }
                              updateVariables((vars) =>
                                vars.filter((item) => item.id !== v.id),
                              );
                            }}
                            className="rounded p-1 text-[var(--text-muted)] hover:bg-rose-500/10 hover:text-[var(--danger)]"
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      );
                    })
                  )}
                </div>
              </div>
            </>
          )}
        </div>

        <div className="flex justify-end gap-2 border-t border-[var(--border-subtle)] px-4 py-3">
          <button
            type="button"
            onClick={onClose}
            className="rounded border border-[var(--border-subtle)] px-3 py-1.5 text-xs hover:bg-[var(--bg-subtle)]"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={loading || !entity}
            onClick={handleSave}
            className="flex items-center gap-1.5 rounded bg-[var(--accent)] px-3.5 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-40"
          >
            <Save className="h-3.5 w-3.5" /> Save Changes
          </button>
        </div>
      </div>
    </div>
  );
}
