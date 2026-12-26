import type { Monaco } from "@monaco-editor/react";

/**
 * The editor theme to use for a resolved appearance.
 *
 * Light mode used to fall through to Monaco's stock `vs`, whose blue-and-red
 * palette belongs to VS Code and matched nothing else in the window. Both
 * appearances now use the same token roles — keywords violet, strings green,
 * numbers amber — at lightnesses that hold their contrast on each background.
 */
export function editorThemeFor(resolvedTheme: string | undefined): string {
  return resolvedTheme === "light" ? "cosmonaut-light" : "cosmonaut-dark";
}

// Terminal-inspired Monaco theme matching the Cosmonaut design system.
// Keywords=violet, strings=green, numbers=amber, identifiers=fg, accent cursor.
// Shared by the SQL editor and the read-only JSON results viewer.
export function defineEditorThemes(monaco: Monaco) {
  monaco.editor.defineTheme("cosmonaut-light", {
    base: "vs",
    inherit: true,
    rules: [
      { token: "", foreground: "1d1d1f" },
      { token: "keyword", foreground: "6c3fd1" },
      { token: "keyword.sql", foreground: "6c3fd1" },
      { token: "operator", foreground: "6e6e73" },
      { token: "operator.sql", foreground: "6e6e73" },
      { token: "delimiter", foreground: "6e6e73" },
      { token: "string", foreground: "1a7f4b" },
      { token: "string.sql", foreground: "1a7f4b" },
      { token: "string.value.json", foreground: "1a7f4b" },
      { token: "string.key.json", foreground: "0b62c4" },
      { token: "number", foreground: "9a5b00" },
      { token: "keyword.json", foreground: "6c3fd1" },
      { token: "predefined", foreground: "0b62c4" },
      { token: "predefined.sql", foreground: "0b62c4" },
      { token: "identifier", foreground: "1d1d1f" },
      { token: "comment", foreground: "78787d", fontStyle: "italic" },
    ],
    colors: {
      "editor.background": "#ffffff",
      "editor.foreground": "#1d1d1f",
      "editorLineNumber.foreground": "#b0b0b6",
      "editorLineNumber.activeForeground": "#5f5f66",
      "editorCursor.foreground": "#0b62c4",
      "editor.selectionBackground": "#0b62c433",
      "editor.lineHighlightBackground": "#0000000a",
      "editor.lineHighlightBorder": "#00000000",
      "editorIndentGuide.background1": "#00000014",
      "editorWhitespace.foreground": "#00000018",
      "editorGutter.background": "#ffffff",
    },
  });

  monaco.editor.defineTheme("cosmonaut-dark", {
    base: "vs-dark",
    inherit: true,
    rules: [
      { token: "", foreground: "e9ecf3" },
      { token: "keyword", foreground: "b196f6" },
      { token: "keyword.sql", foreground: "b196f6" },
      { token: "operator", foreground: "7c8599" },
      { token: "operator.sql", foreground: "7c8599" },
      { token: "delimiter", foreground: "7c8599" },
      { token: "string", foreground: "54d597" },
      { token: "string.sql", foreground: "54d597" },
      { token: "string.value.json", foreground: "54d597" },
      { token: "string.key.json", foreground: "49a8f4" },
      { token: "number", foreground: "f3b14d" },
      { token: "keyword.json", foreground: "b196f6" },
      { token: "predefined", foreground: "49a8f4" },
      { token: "predefined.sql", foreground: "49a8f4" },
      { token: "identifier", foreground: "e9ecf3" },
      { token: "comment", foreground: "535c6f", fontStyle: "italic" },
    ],
    colors: {
      "editor.background": "#0e1219",
      "editor.foreground": "#e9ecf3",
      "editorLineNumber.foreground": "#535c6f",
      "editorLineNumber.activeForeground": "#b3bbcb",
      "editorCursor.foreground": "#49a8f4",
      "editor.selectionBackground": "#49a8f459",
      "editor.lineHighlightBackground": "#ffffff08",
      "editor.lineHighlightBorder": "#00000000",
      "editorIndentGuide.background1": "#ffffff12",
      "editorWhitespace.foreground": "#ffffff14",
      "editorGutter.background": "#0e1219",
    },
  });
}
