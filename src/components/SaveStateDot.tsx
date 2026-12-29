import type { EntitySaveState } from "../ipc/types";

const METHOD_COLORS: Record<string, string> = {
  GET: "text-teal-600 dark:text-teal-400",
  POST: "text-indigo-600 dark:text-indigo-400",
  PUT: "text-amber-600 dark:text-amber-400",
  PATCH: "text-violet-600 dark:text-violet-400",
  DELETE: "text-rose-600 dark:text-rose-400",
  HEAD: "text-sky-600 dark:text-sky-400",
  OPTIONS: "text-slate-600 dark:text-slate-400",
  TRACE: "text-slate-500 dark:text-slate-400",
  CONNECT: "text-slate-500 dark:text-slate-400",
};

export function methodColor(method: string): string {
  return METHOD_COLORS[method.toUpperCase()] ?? "text-[var(--text-secondary)]";
}

export function SaveStateDot({ state }: { state: EntitySaveState }) {
  if (state === "clean") return null;
  if (state === "draft") {
    return (
      <span
        title="Uncommitted local draft (press Ctrl+S to save)"
        className="inline-block h-2 w-2 shrink-0 rounded-full bg-amber-500"
      />
    );
  }
  if (state === "new") {
    return (
      <span
        title="New uncommitted item"
        className="inline-block h-2 w-2 shrink-0 rounded-full bg-teal-500"
      />
    );
  }
  if (state === "pending_sync") {
    return (
      <span
        title="Saved locally — waiting for manual sync"
        className="inline-block h-2 w-2 shrink-0 rounded-full bg-indigo-500"
      />
    );
  }
  return (
    <span
      title="Unresolved synchronization conflict"
      className="inline-block h-2 w-2 shrink-0 rounded-full bg-rose-500"
    />
  );
}
