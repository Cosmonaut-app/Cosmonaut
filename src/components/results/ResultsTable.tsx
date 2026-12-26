import {
  type ColumnDef,
  columnSizingFeature,
  columnVisibilityFeature,
  createSortedRowModel,
  flexRender,
  rowSortingFeature,
  type SortingState,
  sortFn_alphanumeric,
  sortFn_datetime,
  sortFn_text,
  tableFeatures,
  useTable,
} from "@tanstack/react-table";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDown, ArrowUp, Lock } from "lucide-react";
import { memo, useCallback, useMemo, useRef, useState } from "react";
import { useQueryStore } from "@/stores/queryStore";

const ROW_HEIGHT = 28;

type Doc = Record<string, unknown>;

const EMPTY_DOCS: Doc[] = [];

// The auto sort functions v8 bundled implicitly; v9 picks among whichever are registered.
const features = tableFeatures({
  columnSizingFeature,
  columnVisibilityFeature,
  rowSortingFeature,
  sortedRowModel: createSortedRowModel(),
  sortFns: { alphanumeric: sortFn_alphanumeric, datetime: sortFn_datetime, text: sortFn_text },
});

const systemProps = new Set(["_rid", "_self", "_etag", "_attachments", "_ts"]);

function sortKeys(keys: string[]): string[] {
  return keys.sort((a, b) => {
    if (a === "id") return -1;
    if (b === "id") return 1;
    const aSystem = systemProps.has(a);
    const bSystem = systemProps.has(b);
    if (aSystem && !bSystem) return 1;
    if (!aSystem && bSystem) return -1;
    return a.localeCompare(b);
  });
}

// Type-colored cell rendering — mirrors the design system's dtable:
// id=accent · number=amber · string=green(quoted) · bool=violet · null=muted.
const CellValue = memo(function CellValue({ value, isId }: { value: unknown; isId?: boolean }) {
  if (value === null || value === undefined)
    return <span className="text-muted-foreground italic">null</span>;
  if (isId) return <span className="text-primary">{String(value)}</span>;
  if (typeof value === "number") return <span className="text-cosmic-warning">{value}</span>;
  if (typeof value === "boolean")
    return <span className="text-cosmic-violet">{String(value)}</span>;
  if (typeof value === "string") return <span className="text-cosmic-success">"{value}"</span>;
  if (typeof value === "object")
    return <span className="text-muted-foreground">{JSON.stringify(value)}</span>;
  return <>{String(value)}</>;
});

export const ResultsTable = memo(function ResultsTable() {
  // Fine-grained selectors: only re-render when documents or activeTabId change
  const activeTabId = useQueryStore((s) => s.activeTabId);
  const clientEncryptionPolicy = useQueryStore((s) => {
    const tab = s.tabs.find((t) => t.id === s.activeTabId);
    return tab?.clientEncryptionPolicy ?? null;
  });
  const data = useQueryStore((s) => {
    const tab = s.tabs.find((t) => t.id === s.activeTabId);
    return tab?.result?.documents ?? EMPTY_DOCS;
  });
  const selectedIndex = useQueryStore((s) => {
    const tab = s.tabs.find((t) => t.id === s.activeTabId);
    return tab?.selectedDocumentIndex ?? null;
  });
  const updateTab = useQueryStore((s) => s.updateTab);
  const [sorting, setSorting] = useState<SortingState>([]);
  const encryptedTopLevelKeys = useMemo(() => {
    const keys = new Set<string>();
    for (const path of clientEncryptionPolicy?.included_paths ?? []) {
      const topLevelKey = path.path.split("/").filter(Boolean)[0];
      if (topLevelKey) keys.add(topLevelKey);
    }
    return keys;
  }, [clientEncryptionPolicy]);

  // Compute column keys by sampling first 100 docs (avoids scanning all 10k)
  const columnKeys = useMemo(() => {
    if (data.length === 0) return [];
    const allKeys = new Set<string>();
    const sampleSize = Math.min(data.length, 100);
    for (let i = 0; i < sampleSize; i++) {
      for (const k of Object.keys(data[i])) allKeys.add(k);
    }
    return sortKeys(Array.from(allKeys));
  }, [data]);

  const columns = useMemo<ColumnDef<typeof features, Doc>[]>(
    () =>
      columnKeys.map((key) => ({
        accessorKey: key,
        header: key,
        cell: ({ getValue }) => <CellValue value={getValue()} isId={key === "id"} />,
        size: key === "id" ? 250 : 150,
      })),
    [columnKeys],
  );

  const table = useTable({
    features,
    data,
    columns,
    state: { sorting },
    onSortingChange: setSorting,
  });

  const { rows } = table.getRowModel();

  const scrollRef = useRef<HTMLDivElement>(null);

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 20,
  });

  const handleRowClick = useCallback(
    (index: number) => {
      if (!activeTabId) return;
      const doc = data[index];
      updateTab(activeTabId, {
        selectedDocumentIndex: index,
        editedDocument: JSON.stringify(doc, null, 2),
        resultView: "document",
      });
    },
    [activeTabId, data, updateTab],
  );

  if (data.length === 0) {
    return (
      <div className="flex h-full items-center justify-center text-sm text-muted-foreground">
        No results
      </div>
    );
  }

  const headerGroups = table.getHeaderGroups();

  return (
    <div ref={scrollRef} className="h-full overflow-auto">
      <table className="w-full border-collapse text-xs" style={{ tableLayout: "fixed" }}>
        <thead className="sticky top-0 z-10 bg-card/95 backdrop-blur-sm">
          {headerGroups.map((headerGroup) => (
            <tr key={headerGroup.id}>
              {headerGroup.headers.map((header) => (
                <th
                  key={header.id}
                  className="cursor-pointer select-none border-b border-border/70 px-2 py-1.5 text-left text-[10px] font-semibold uppercase tracking-wider text-muted-foreground/80 transition-colors hover:bg-accent/30 hover:text-foreground"
                  style={{ width: header.getSize() }}
                  onClick={header.column.getToggleSortingHandler()}
                >
                  <div className="flex items-center gap-1">
                    <span className="truncate font-mono normal-case tracking-normal text-[11px] text-muted-foreground">
                      {flexRender(header.column.columnDef.header, header.getContext())}
                    </span>
                    {encryptedTopLevelKeys.has(String(header.column.id)) && (
                      <span title="Container encryption policy includes this field">
                        <Lock className="h-2.5 w-2.5 text-amber-600 dark:text-amber-300" />
                      </span>
                    )}
                    {{
                      asc: <ArrowUp className="h-2.5 w-2.5 text-cosmic-cyan" />,
                      desc: <ArrowDown className="h-2.5 w-2.5 text-cosmic-cyan" />,
                    }[header.column.getIsSorted() as string] ?? null}
                  </div>
                </th>
              ))}
            </tr>
          ))}
        </thead>
        <tbody
          style={{
            height: `${virtualizer.getTotalSize()}px`,
            position: "relative",
            display: "block",
          }}
        >
          {virtualizer.getVirtualItems().map((virtualRow) => {
            const row = rows[virtualRow.index];
            const isSelected = selectedIndex === row.index;
            const isEven = virtualRow.index % 2 === 0;
            return (
              <tr
                key={row.id}
                data-index={virtualRow.index}
                className={`group cursor-pointer border-b border-border/30 transition-colors ${
                  isSelected
                    ? "bg-cosmic-cyan/10 hover:bg-cosmic-cyan/15"
                    : isEven
                      ? "bg-transparent hover:bg-accent/25"
                      : "bg-muted/20 hover:bg-accent/25"
                }`}
                style={{
                  position: "absolute",
                  top: 0,
                  left: 0,
                  width: "100%",
                  height: `${virtualRow.size}px`,
                  transform: `translateY(${virtualRow.start}px)`,
                  display: "table",
                  tableLayout: "fixed",
                }}
                onClick={() => handleRowClick(row.index)}
              >
                {row.getVisibleCells().map((cell, cellIndex) => (
                  <td
                    key={cell.id}
                    className={`max-w-[300px] truncate px-2 py-1 font-mono text-[11px] ${
                      cellIndex === 0 && isSelected
                        ? "border-l-2 border-l-cosmic-cyan"
                        : cellIndex === 0
                          ? "border-l-2 border-l-transparent"
                          : ""
                    }`}
                    style={{ width: cell.column.getSize() }}
                  >
                    {flexRender(cell.column.columnDef.cell, cell.getContext())}
                  </td>
                ))}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
});
