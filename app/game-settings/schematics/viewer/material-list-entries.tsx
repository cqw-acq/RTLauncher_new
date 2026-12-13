export function MaterialListEntries({ blockCounts }: { blockCounts: Record<string, number> }) {
  return (
    <>
      {Object.entries(blockCounts)
        .sort(([, a], [, b]) => b - a)
        .map(([key, val]) => (
          <div
            key={key}
            className="flex items-center justify-between px-4 py-1.5 text-xs border-b border-zinc-800/50 last:border-0 hover:bg-zinc-800/50"
          >
            <span className="truncate mr-2 text-zinc-300">{key.replace("minecraft:", "")}</span>
            <span className="font-mono text-zinc-500 flex-shrink-0">{val.toLocaleString()}</span>
          </div>
        ))}
    </>
  );
}
