import Editor from "@monaco-editor/react";
import type { editor } from "monaco-editor";
import { useTheme } from "next-themes";
import { useCallback, useRef } from "react";
import { toast } from "sonner";
import { defineEditorThemes, editorThemeFor } from "@/lib/monacoTheme";
import { useQueryStore } from "@/stores/queryStore";

export function QueryEditor() {
  const { tabs, activeTabId, updateTab, executeQuery } = useQueryStore();
  const activeTab = tabs.find((t) => t.id === activeTabId);
  const editorRef = useRef<editor.IStandaloneCodeEditor | null>(null);
  const { resolvedTheme } = useTheme();
  const editorTheme = editorThemeFor(resolvedTheme);

  const handleMount = useCallback(
    (editor: editor.IStandaloneCodeEditor) => {
      editorRef.current = editor;

      // Ctrl/Cmd+Enter to execute
      editor.addAction({
        id: "execute-query",
        label: "Execute Query",
        keybindings: [
          // Monaco KeyMod.CtrlCmd | Monaco KeyCode.Enter
          2048 | 3,
        ],
        run: () => {
          if (activeTab) {
            if (!activeTab.query.trim()) {
              toast.error("Query is empty. Enter a SQL query before executing.");
              return;
            }
            if (!activeTab.useCrossPartition && !activeTab.partitionKeyValue.trim()) {
              toast.error("Partition key value is required, or enable cross-partition.");
              return;
            }
            void executeQuery(activeTab.id);
          }
        },
      });

      editor.focus();
    },
    [activeTab, executeQuery],
  );

  if (!activeTab) return null;

  return (
    <Editor
      height="100%"
      language="sql"
      theme={editorTheme}
      value={activeTab.query}
      beforeMount={defineEditorThemes}
      onChange={(value) => updateTab(activeTab.id, { query: value ?? "" })}
      onMount={handleMount}
      options={{
        minimap: { enabled: false },
        fontFamily: '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
        fontLigatures: true,
        fontSize: 14,
        lineNumbers: "on",
        scrollBeyondLastLine: false,
        wordWrap: "on",
        automaticLayout: true,
        tabSize: 2,
        padding: { top: 8 },
        renderLineHighlight: "gutter",
        scrollbar: {
          verticalScrollbarSize: 10,
          horizontalScrollbarSize: 10,
        },
      }}
    />
  );
}
