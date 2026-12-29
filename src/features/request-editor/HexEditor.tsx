import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { api, isTauriRuntime } from "../../ipc/commands";
import type { BlobInfoDto } from "../../ipc/types";

interface HexEditorProps {
  blobId: string;
  totalSize: number;
  readOnly?: boolean;
  onPatched?: (updated: BlobInfoDto) => void;
}

const PAGE_BYTES = 256; // 16 rows x 16 bytes per page — instant & O(1) memory even for multi-GB blobs

export function HexEditor({
  blobId,
  totalSize,
  readOnly = false,
  onPatched,
}: HexEditorProps) {
  const [page, setPage] = useState(0);
  const [bytes, setBytes] = useState<number[]>([]);
  const [loading, setLoading] = useState(false);
  const [editingIndex, setEditingIndex] = useState<number | null>(null);
  const [hexDraft, setHexDraft] = useState("");
  const [error, setError] = useState<string | null>(null);

  const totalPages = Math.max(1, Math.ceil(totalSize / PAGE_BYTES));
  const offset = page * PAGE_BYTES;

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    setLoading(true);
    setError(null);
    api
      .readBlobWindow(blobId, offset, PAGE_BYTES)
      .then((win) => {
        if (active) setBytes(win.bytes);
      })
      .catch((err) => {
        if (active) setError(String(err));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [blobId, offset]);

  const commitByteEdit = async (localIdx: number) => {
    setEditingIndex(null);
    if (readOnly || !isTauriRuntime()) return;
    const cleaned = hexDraft.trim();
    if (!/^[0-9a-fA-F]{1,2}$/.test(cleaned)) return;
    const parsed = parseInt(cleaned, 16);
    if (parsed === bytes[localIdx]) return;

    try {
      const updated = await api.patchBinaryBlob(blobId, offset + localIdx, [
        parsed,
      ]);
      onPatched?.(updated);
    } catch (err) {
      setError(String(err));
    }
  };

  const rows: number[][] = [];
  for (let i = 0; i < bytes.length; i += 16) {
    rows.push(bytes.slice(i, i + 16));
  }

  return (
    <div className="flex flex-col rounded border border-[var(--border-subtle)] bg-[var(--bg-canvas)] text-xs">
      <div className="flex items-center justify-between border-b border-[var(--border-subtle)] bg-[var(--bg-subtle)] px-2.5 py-1.5 text-[11px]">
        <span className="font-mono-tabular text-[var(--text-secondary)]">
          HEX {readOnly ? "Viewer" : "Editor"} · {totalSize.toLocaleString()}{" "}
          bytes (showing {offset.toString(16).toUpperCase().padStart(8, "0")}–
          {(offset + Math.max(0, bytes.length - 1))
            .toString(16)
            .toUpperCase()
            .padStart(8, "0")}
          )
        </span>
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            disabled={page === 0}
            onClick={() => setPage((p) => Math.max(0, p - 1))}
            className="rounded border border-[var(--border-subtle)] p-0.5 hover:bg-[var(--bg-hover)] disabled:opacity-40"
          >
            <ChevronLeft className="h-3.5 w-3.5" />
          </button>
          <span className="font-mono-tabular">
            {page + 1} / {totalPages}
          </span>
          <button
            type="button"
            disabled={page + 1 >= totalPages}
            onClick={() => setPage((p) => Math.min(totalPages - 1, p + 1))}
            className="rounded border border-[var(--border-subtle)] p-0.5 hover:bg-[var(--bg-hover)] disabled:opacity-40"
          >
            <ChevronRight className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {error && (
        <div className="p-2 text-[11px] text-[var(--danger)]">{error}</div>
      )}

      <div className="overflow-x-auto p-2 font-mono-tabular text-[11px] leading-5">
        {loading ? (
          <div className="py-4 text-center text-[var(--text-muted)]">
            Loading bytes from SQLite BLOB...
          </div>
        ) : bytes.length === 0 ? (
          <div className="py-4 text-center text-[var(--text-muted)]">
            Empty binary payload (0 bytes).
          </div>
        ) : (
          <div className="space-y-0.5">
            {rows.map((row, rIdx) => {
              const rowOffset = offset + rIdx * 16;
              return (
                <div key={rowOffset} className="flex items-center gap-3">
                  <span className="w-16 shrink-0 select-none text-[var(--text-muted)]">
                    {rowOffset.toString(16).toUpperCase().padStart(8, "0")}
                  </span>

                  <div className="flex flex-1 gap-1">
                    {Array.from({ length: 16 }).map((_, cIdx) => {
                      const localIdx = rIdx * 16 + cIdx;
                      const byte = row[cIdx];
                      if (byte === undefined) {
                        return (
                          <span key={cIdx} className="inline-block w-5">
                            {"  "}
                          </span>
                        );
                      }
                      const hex = byte.toString(16).toUpperCase().padStart(2, "0");
                      if (editingIndex === localIdx) {
                        return (
                          <input
                            key={cIdx}
                            autoFocus
                            maxLength={2}
                            value={hexDraft}
                            onChange={(e) => setHexDraft(e.target.value)}
                            onBlur={() => commitByteEdit(localIdx)}
                            onKeyDown={(e) => {
                              if (e.key === "Enter") commitByteEdit(localIdx);
                              if (e.key === "Escape") setEditingIndex(null);
                            }}
                            className="w-6 rounded border border-[var(--accent)] bg-[var(--bg-surface)] px-0.5 text-center text-[11px] outline-none"
                          />
                        );
                      }
                      return (
                        <button
                          key={cIdx}
                          type="button"
                          disabled={readOnly}
                          title={
                            readOnly
                              ? `Offset 0x${(offset + localIdx).toString(16)} (${byte})`
                              : `Click to edit byte at 0x${(offset + localIdx).toString(16)}`
                          }
                          onClick={() => {
                            if (readOnly) return;
                            setEditingIndex(localIdx);
                            setHexDraft(hex);
                          }}
                          className={`w-5 rounded text-center ${
                            cIdx === 7 ? "mr-1.5" : ""
                          } ${
                            readOnly
                              ? "cursor-default"
                              : "hover:bg-[var(--accent-soft)] hover:text-[var(--accent-text)]"
                          }`}
                        >
                          {hex}
                        </button>
                      );
                    })}
                  </div>

                  <span className="w-36 shrink-0 border-l border-[var(--border-subtle)] pl-2 text-[var(--text-secondary)]">
                    {row
                      .map((b) => (b >= 32 && b <= 126 ? String.fromCharCode(b) : "."))
                      .join("")}
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
