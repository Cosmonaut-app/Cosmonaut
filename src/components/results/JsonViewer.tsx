import Editor from "@monaco-editor/react";
import { useTheme } from "next-themes";
import { memo, useMemo } from "react";
import { defineEditorThemes, editorThemeFor } from "@/lib/monacoTheme";
import { useQueryStore } from "@/stores/queryStore";

const EMPTY_DOCS: Record<string, unknown>[] = [];

export const JsonViewer = memo(function JsonViewer() {
  const documents = useQueryStore((s) => {
    const tab = s.tabs.find((t) => t.id === s.activeTabId);
    return tab?.result?.documents ?? EMPTY_DOCS;
  });
  const { resolvedTheme } = useTheme();
  const editorTheme = editorThemeFor(resolvedTheme);

  const jsonContent = useMemo(() => JSON.stringify(documents, null, 2), [documents]);

  if (documents.length === 0) return null;

  return (
    <Editor
      height="100%"
      language="json"
      theme={editorTheme}
      value={jsonContent}
      beforeMount={defineEditorThemes}
      options={{
        readOnly: true,
        minimap: { enabled: false },
        fontFamily: '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
        fontSize: 13,
        lineNumbers: "on",
        scrollBeyondLastLine: false,
        wordWrap: "on",
        automaticLayout: true,
        padding: { top: 8 },
        scrollbar: {
          verticalScrollbarSize: 10,
          horizontalScrollbarSize: 10,
        },
      }}
    />
  );
});
