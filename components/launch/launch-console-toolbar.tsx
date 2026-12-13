"use client";

import { Button } from "@/components/ui/button";
import { Copy, Search } from "lucide-react";
import { cn } from "@/lib/utils";
import type { useI18n } from "@/components/i18n/use-i18n";
import {
  LOG_LEVELS,
  levelBgColors,
  levelColors,
  levelDotColors,
  type LogLevel,
} from "@/components/launch/launch-console-helpers";

type Translate = ReturnType<typeof useI18n>["t"];

interface LogLevelButtonProps {
  level: LogLevel;
  count: number;
  visible: boolean;
  onToggle: () => void;
  label: string;
}

function LogLevelButton({ level, count, visible, onToggle, label }: LogLevelButtonProps) {
  return (
    <Button
      variant={visible ? "secondary" : "ghost"}
      size="sm"
      className={cn(
        "h-6 text-[11px] px-2 gap-1 transition-all",
        visible ? levelBgColors[level] : "opacity-50 hover:opacity-80"
      )}
      onClick={onToggle}
    >
      <span className={cn("size-1.5 rounded-full", levelDotColors[level])} />
      <span className={cn("font-medium", levelColors[level])}>{label}</span>
      {count > 0 && (
        <span className="text-muted-foreground/70">{count}</span>
      )}
    </Button>
  );
}

interface LogLevelFilterBarProps {
  levelCounts: Record<LogLevel, number>;
  visibleLevels: Record<LogLevel, boolean>;
  toggleLevel: (level: LogLevel) => void;
  t: Translate;
}

export function LogLevelFilterBar({ levelCounts, visibleLevels, toggleLevel, t }: LogLevelFilterBarProps) {
  return (
    <div className="flex items-center gap-1 flex-wrap">
      {LOG_LEVELS.map((level) => (
        <LogLevelButton
          key={level}
          level={level}
          count={levelCounts[level]}
          visible={visibleLevels[level]}
          onToggle={() => toggleLevel(level)}
          label={t(`launch.log.level.${level}` as any)}
        />
      ))}
    </div>
  );
}

interface LogDisplayOptionsProps {
  autoScroll: boolean;
  setAutoScroll: (value: boolean) => void;
  wrapText: boolean;
  setWrapText: (value: boolean) => void;
  searchText: string;
  setSearchText: (value: string) => void;
  t: Translate;
}

export function LogDisplayOptions({
  autoScroll,
  setAutoScroll,
  wrapText,
  setWrapText,
  searchText,
  setSearchText,
  t,
}: LogDisplayOptionsProps) {
  return (
    <div className="flex items-center gap-3 text-xs text-muted-foreground">
      <label className="flex items-center gap-1.5 cursor-pointer select-none">
        <input
          type="checkbox"
          checked={autoScroll}
          onChange={(e) => setAutoScroll(e.target.checked)}
          className="size-3 accent-primary"
        />
        {t("launch.log.autoScroll")}
      </label>
      <label className="flex items-center gap-1.5 cursor-pointer select-none">
        <input
          type="checkbox"
          checked={wrapText}
          onChange={(e) => setWrapText(e.target.checked)}
          className="size-3 accent-primary"
        />
        {t("launch.log.wrapText")}
      </label>
      <div className="flex-1 relative">
        <Search className="absolute left-2 top-1/2 -translate-y-1/2 size-3 text-muted-foreground" />
        <input
          type="text"
          value={searchText}
          onChange={(e) => setSearchText(e.target.value)}
          placeholder={t("launch.log.search")}
          className="w-full h-6 pl-7 pr-2 text-xs rounded bg-muted/50 border border-border focus:outline-none focus:ring-1 focus:ring-primary/30"
        />
      </div>
    </div>
  );
}

interface LogSelectionActionsProps {
  selectedIds: Set<number>;
  handleCopySelected: () => void;
  setSelectedIds: (value: Set<number>) => void;
  t: Translate;
}

export function LogSelectionActions({
  selectedIds,
  handleCopySelected,
  setSelectedIds,
  t,
}: LogSelectionActionsProps) {
  return (
    <>
      <span>{t("launch.log.selected", { count: selectedIds.size })}</span>
      <Button
        size="sm"
        variant="outline"
        className="h-5 text-[10px] px-2"
        onClick={handleCopySelected}
      >
        <Copy className="size-3 mr-1" />
        {t("launch.log.copySelected")}
      </Button>
      <Button
        size="sm"
        variant="ghost"
        className="h-5 text-[10px] px-2"
        onClick={() => setSelectedIds(new Set())}
      >
        {t("launch.log.deselectAll")}
      </Button>
    </>
  );
}
