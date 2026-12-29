import { useEffect, useRef } from "react";
import { EditorState, Compartment } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  MatchDecorator,
  ViewPlugin,
  type ViewUpdate,
  keymap,
  lineNumbers,
  placeholder as cmPlaceholder,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import {
  HighlightStyle,
  syntaxHighlighting,
} from "@codemirror/language";
import { tags } from "@lezer/highlight";
import { json } from "@codemirror/lang-json";
import { xml } from "@codemirror/lang-xml";
import { html } from "@codemirror/lang-html";
import { javascript } from "@codemirror/lang-javascript";
import { markdown } from "@codemirror/lang-markdown";
import { yaml } from "@codemirror/lang-yaml";
import type { EffectiveVariableDto } from "../../ipc/types";

export type CodeLanguage =
  | "json"
  | "xml"
  | "yaml"
  | "html"
  | "javascript"
  | "markdown"
  | "text";

interface CodeMirrorEditorProps {
  value: string;
  language: CodeLanguage;
  readOnly?: boolean;
  placeholder?: string;
  variables?: EffectiveVariableDto[];
  onChange?: (next: string) => void;
  onVariableClick?: (name: string, x: number, y: number) => void;
  className?: string;
}

const apioHighlightStyle = HighlightStyle.define([
  { tag: tags.keyword, color: "#8b5cf6" },
  { tag: tags.propertyName, color: "#0d9488" },
  { tag: tags.string, color: "#16a34a" },
  { tag: tags.number, color: "#d97706" },
  { tag: tags.bool, color: "#2563eb" },
  { tag: tags.null, color: "#64748b" },
  { tag: tags.comment, color: "#94a3b8", fontStyle: "italic" },
  { tag: tags.tagName, color: "#0284c7" },
  { tag: tags.attributeName, color: "#d97706" },
]);

const apioTheme = EditorView.theme({
  "&": {
    height: "100%",
    fontSize: "12px",
    fontFamily: "var(--font-mono)",
    backgroundColor: "var(--bg-canvas)",
    color: "var(--text-primary)",
  },
  ".cm-scroller": {
    overflow: "auto",
    fontFamily: "var(--font-mono)",
  },
  ".cm-gutters": {
    backgroundColor: "var(--bg-subtle)",
    color: "var(--text-muted)",
    borderRight: "1px solid var(--border-subtle)",
  },
  ".cm-content": {
    caretColor: "var(--accent)",
    padding: "6px 0",
  },
  ".cm-activeLine": {
    backgroundColor: "transparent",
  },
  ".apio-var-resolved": {
    backgroundColor: "var(--accent-soft)",
    color: "var(--accent-text)",
    borderRadius: "3px",
    padding: "0 2px",
    cursor: "pointer",
    fontWeight: "600",
  },
  ".apio-var-unresolved": {
    backgroundColor: "rgba(245, 158, 11, 0.16)",
    color: "#d97706",
    borderBottom: "1px dashed #d97706",
    borderRadius: "3px",
    padding: "0 2px",
    cursor: "pointer",
    fontWeight: "600",
  },
});

function languageExtension(lang: CodeLanguage) {
  switch (lang) {
    case "json":
      return json();
    case "xml":
      return xml();
    case "yaml":
      return yaml();
    case "html":
      return html();
    case "javascript":
      return javascript();
    case "markdown":
      return markdown();
    case "text":
    default:
      return [];
  }
}

function buildVariablePlugin(
  varMapRef: React.MutableRefObject<Map<string, EffectiveVariableDto>>,
) {
  const matcher = new MatchDecorator({
    regexp: /(?<!\\)\{\{\s*([^{}\s][^{}]*?)\s*\}\}/g,
    decoration: (match) => {
      const name = match[1].trim();
      const info = varMapRef.current.get(name);
      const tooltip = info
        ? `${info.scope === "collection" ? "Collection" : "Project"} variable${
            info.overrides_project ? " (overrides Project)" : ""
          }: ${info.is_secret ? "•••••• (OS Keyring)" : info.value ?? ""} — Click to edit`
        : `Unresolved variable "{{${name}}}" — Click to create`;

      return Decoration.mark({
        class: info ? "apio-var-resolved" : "apio-var-unresolved",
        attributes: {
          "data-apio-var": name,
          title: tooltip,
        },
      });
    },
  });

  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      constructor(view: EditorView) {
        this.decorations = matcher.createDeco(view);
      }
      update(update: ViewUpdate) {
        this.decorations = matcher.updateDeco(update, this.decorations);
      }
    },
    { decorations: (v) => v.decorations },
  );
}

export function CodeMirrorEditor({
  value,
  language,
  readOnly = false,
  placeholder,
  variables = [],
  onChange,
  onVariableClick,
  className = "",
}: CodeMirrorEditorProps) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const langCompartment = useRef(new Compartment());
  const readOnlyCompartment = useRef(new Compartment());
  const varMapRef = useRef<Map<string, EffectiveVariableDto>>(new Map());
  const onChangeRef = useRef(onChange);
  const onVarClickRef = useRef(onVariableClick);

  onChangeRef.current = onChange;
  onVarClickRef.current = onVariableClick;

  varMapRef.current = new Map(variables.map((v) => [v.name, v]));

  useEffect(() => {
    if (!hostRef.current) return;

    const state = EditorState.create({
      doc: value,
      extensions: [
        lineNumbers(),
        history(),
        keymap.of([...defaultKeymap, ...historyKeymap]),
        syntaxHighlighting(apioHighlightStyle),
        apioTheme,
        langCompartment.current.of(languageExtension(language)),
        readOnlyCompartment.current.of(EditorState.readOnly.of(readOnly)),
        placeholder ? cmPlaceholder(placeholder) : [],
        buildVariablePlugin(varMapRef),
        EditorView.updateListener.of((update) => {
          if (update.docChanged && onChangeRef.current) {
            onChangeRef.current(update.state.doc.toString());
          }
        }),
        EditorView.domEventHandlers({
          click: (event) => {
            const target = event.target as HTMLElement | null;
            const varEl = target?.closest?.("[data-apio-var]") as HTMLElement | null;
            const name = varEl?.getAttribute("data-apio-var");
            if (name && onVarClickRef.current) {
              onVarClickRef.current(name, event.clientX, event.clientY);
              return true;
            }
            return false;
          },
        }),
      ],
    });

    const view = new EditorView({ state, parent: hostRef.current });
    viewRef.current = view;

    return () => {
      view.destroy();
      viewRef.current = null;
    };
    // Recreate when variable lookup map size/names change so MatchDecorator refreshes tooltips
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [variables.map((v) => `${v.name}:${v.scope}:${v.value ?? ""}:${v.is_secret}`).join("|")]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    if (view.state.doc.toString() !== value) {
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: value },
      });
    }
  }, [value]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({
      effects: [
        langCompartment.current.reconfigure(languageExtension(language)),
        readOnlyCompartment.current.reconfigure(EditorState.readOnly.of(readOnly)),
      ],
    });
  }, [language, readOnly]);

  return (
    <div
      ref={hostRef}
      className={`h-full w-full overflow-hidden rounded border border-[var(--border-subtle)] ${className}`}
    />
  );
}
