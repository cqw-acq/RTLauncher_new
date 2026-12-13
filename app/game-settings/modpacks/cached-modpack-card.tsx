"use client";

import type React from "react";
import { FileArchive, Play, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import {
  formatLabel,
  formatSize,
  type CachedModpackEntry,
} from "./modpacks-helpers";

interface CachedModpackCardProps {
  entry: CachedModpackEntry;
  selectedFromCache: CachedModpackEntry | null;
  handlePickFromCache: (entry: CachedModpackEntry) => void;
  handleInstall: (path: string) => Promise<void>;
  handleDeleteCached: (entry: CachedModpackEntry, e: React.MouseEvent) => Promise<void>;
}

export function CachedModpackCard({
  entry,
  selectedFromCache,
  handlePickFromCache,
  handleInstall,
  handleDeleteCached,
}: CachedModpackCardProps) {
  const isSelected =
    selectedFromCache &&
    selectedFromCache.full_path === entry.full_path;
  return (
    <div
      className={`rounded-xl border bg-card/40 p-3 transition-all hover:bg-accent/20 cursor-pointer ${
        isSelected
          ? "border-foreground/60 ring-1 ring-foreground/30"
          : ""
      }`}
      onClick={() => handlePickFromCache(entry)}
    >
      <div className="flex items-start gap-2.5">
        <div className="flex size-8 items-center justify-center rounded-lg bg-muted shrink-0">
          <FileArchive className="size-4 text-foreground" />
        </div>
        <div className="flex-1 min-w-0">
          <p className="text-xs font-semibold truncate">
            {entry.name}
          </p>
          <p className="text-[10px] text-muted-foreground truncate mt-0.5">
            {entry.file_name}
          </p>
          <div className="flex items-center gap-1 mt-1.5">
            <Badge variant="outline" className="text-[9px]">
              {formatLabel(entry.format)}
            </Badge>
            <span className="text-[10px] text-muted-foreground tabular-nums">
              {formatSize(entry.file_size)}
            </span>
          </div>
        </div>
        <Button
          size="sm"
          variant="ghost"
          className="size-7 shrink-0 p-0"
          onClick={(e) => {
            e.stopPropagation();
            handleInstall(entry.full_path);
          }}
          title="安装此整合包"
        >
          <Play className="size-3.5" />
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="size-7 shrink-0 p-0 hover:text-red-500"
          onClick={(e) => handleDeleteCached(entry, e)}
          title="删除此缓存整合包"
        >
          <Trash2 className="size-3.5" />
        </Button>
      </div>
    </div>
  );
}
