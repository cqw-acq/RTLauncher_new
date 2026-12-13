"use client";

import { Label } from "@/components/ui/label";
import { Button } from "@/components/ui/button";
import {
  HardDrive,
  Cpu,
  Plus,
  X,
  CheckCircle2,
  Circle,
  Search,
} from "lucide-react";
import type { LauncherPathsConfig } from "@/types";
import { useI18n } from "@/components/i18n/use-i18n";

/** 路径列表条目 */
function PathItem({
  path,
  isSelected,
  isDefault,
  badge,
  canRemove,
  onSelect,
  onRemove,
}: {
  path: string;
  isSelected: boolean;
  isDefault?: boolean;
  badge?: string;
  canRemove: boolean;
  onSelect: () => void;
  onRemove: () => void;
}) {
  const { t } = useI18n();
  return (
    <div
      className={`flex items-center gap-1.5 rounded-md px-2 py-1 cursor-pointer transition-colors text-xs group ${
        isSelected
          ? "bg-primary/10 text-primary"
          : "hover:bg-muted text-muted-foreground"
      }`}
      onClick={onSelect}
    >
      {isSelected ? (
        <CheckCircle2 className="size-3 shrink-0 text-primary" />
      ) : (
        <Circle className="size-3 shrink-0 opacity-40" />
      )}
      <span className="flex-1 break-all leading-snug">{path}</span>
      {badge && (
        <span className="shrink-0 rounded px-1.5 py-0.5 text-[9px] font-medium bg-primary/10 text-primary leading-none">
          {badge}
        </span>
      )}
      {isDefault && (
        <span className="shrink-0 rounded px-1 py-0.5 text-[9px] font-medium bg-muted text-muted-foreground leading-none">
          {t("launch.config.default")}
        </span>
      )}
      {canRemove && (
        <button
          className="shrink-0 opacity-0 group-hover:opacity-100 transition-opacity hover:text-destructive"
          onClick={(e) => { e.stopPropagation(); onRemove(); }}
        >
          <X className="size-3" />
        </button>
      )}
    </div>
  );
}

/** 游戏目录 — 路径列表 */
export function GameDirectorySection({
  pathsCfg,
  savePaths,
  openDialog,
}: {
  pathsCfg: LauncherPathsConfig;
  savePaths: (next: LauncherPathsConfig) => Promise<void>;
  openDialog: (mode: "java" | "minecraft") => Promise<void>;
}) {
  const { t } = useI18n();
  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between">
        <Label className="text-xs text-muted-foreground">
          <HardDrive className="size-3" />
          {t("launch.config.gameDirectory")}
        </Label>
        <Button
          variant="ghost"
          size="sm"
          className="h-6 px-2 text-[10px] text-muted-foreground gap-1"
          onClick={() => openDialog("minecraft")}
        >
          <Plus className="size-3" /> {t("common.add")}
        </Button>
      </div>
      {/* 默认路径始终显示 */}
      {pathsCfg.default_minecraft_path && (
        <PathItem
          path={pathsCfg.default_minecraft_path}
          isSelected={pathsCfg.selected_minecraft_path === pathsCfg.default_minecraft_path}
          isDefault
          canRemove={false}
          onSelect={() =>
            savePaths({ ...pathsCfg, selected_minecraft_path: pathsCfg.default_minecraft_path })
          }
          onRemove={() => {}}
        />
      )}
      {/* 用户手动添加的路径 */}
      {pathsCfg.minecraft_paths
        .filter((p) => p !== pathsCfg.default_minecraft_path)
        .map((p) => (
          <PathItem
            key={p}
            path={p}
            isSelected={pathsCfg.selected_minecraft_path === p}
            canRemove
            onSelect={() => savePaths({ ...pathsCfg, selected_minecraft_path: p })}
            onRemove={() => {
              const next = {
                ...pathsCfg,
                minecraft_paths: pathsCfg.minecraft_paths.filter((x) => x !== p),
                selected_minecraft_path:
                  pathsCfg.selected_minecraft_path === p
                    ? pathsCfg.default_minecraft_path
                    : pathsCfg.selected_minecraft_path,
              };
              savePaths(next);
            }}
          />
        ))}
      {!pathsCfg.default_minecraft_path &&
        pathsCfg.minecraft_paths.length === 0 && (
          <p className="text-[10px] text-muted-foreground/60 px-1">
            {t("launch.config.clickAddToSelectAGameDirectory")}
          </p>
        )}
    </div>
  );
}

/** Java 路径 — 路径列表 */
export function JavaPathSection({
  pathsCfg,
  savePaths,
  openDialog,
  scanning,
  handleScanJava,
}: {
  pathsCfg: LauncherPathsConfig;
  savePaths: (next: LauncherPathsConfig) => Promise<void>;
  openDialog: (mode: "java" | "minecraft") => Promise<void>;
  scanning: boolean;
  handleScanJava: () => Promise<void>;
}) {
  const { t } = useI18n();
  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between">
        <Label className="text-xs text-muted-foreground">
          <Cpu className="size-3" />
          {t("launch.config.javaPath")}
        </Label>
        <div className="flex gap-1">
          <Button
            variant="ghost"
            size="sm"
            className="h-6 px-2 text-[10px] text-muted-foreground gap-1"
            onClick={handleScanJava}
            disabled={scanning}
          >
            <Search className={`size-3 ${scanning ? "animate-spin" : ""}`} />
            {scanning ? t("launch.config.scanning") : t("launch.config.scan")}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            className="h-6 px-2 text-[10px] text-muted-foreground gap-1"
            onClick={() => openDialog("java")}
          >
            <Plus className="size-3" /> {t("common.add")}
          </Button>
        </div>
      </div>
      {pathsCfg.java_paths.length === 0 ? (
        <p className="text-[10px] text-muted-foreground/60 px-1">
          {t("launch.config.clickScanToSearchAutomaticallyOrAddToChoose")}
        </p>
      ) : (
        [...new Set(pathsCfg.java_paths)].map((p) => {
          const inst = pathsCfg.java_installations?.[p];
          const badge = inst ? `Java ${inst.major_version}` : undefined;
          return (
            <PathItem
              key={p}
              path={p}
              isSelected={pathsCfg.selected_java_path === p}
              badge={badge}
              canRemove
              onSelect={() => savePaths({ ...pathsCfg, selected_java_path: p })}
              onRemove={() => {
                const nextPaths = pathsCfg.java_paths.filter((x) => x !== p);
                savePaths({
                  ...pathsCfg,
                  java_paths: nextPaths,
                  selected_java_path:
                    pathsCfg.selected_java_path === p
                      ? (nextPaths[0] ?? "")
                      : pathsCfg.selected_java_path,
                });
              }}
            />
          );
        })
      )}
    </div>
  );
}
