"use client";

import { useState, useEffect, useMemo } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import {
  PackageOpen,
  Loader2,
  ChevronDown,
  ChevronLeft,
} from "lucide-react";
import { cn } from "@/lib/utils";
import { useI18n } from "@/components/i18n/use-i18n";
import { useLaunchContext } from "./launch-provider";
import {
  parsedVersionFromInstance,
  compareMcVersionDesc,
  type ScannedInstance,
  type ParsedVersion,
  type McVersionNode,
  type Step,
} from "./version-selector-helpers";
import { McVersionListItem, VersionListItem } from "./version-selector-list-items";
import { VersionSelectorSearchBar } from "./version-selector-search-bar";

interface VersionSelectorDialogProps {
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  compact?: boolean;
}

export function VersionSelectorDialog({ open: controlledOpen, onOpenChange, compact }: VersionSelectorDialogProps = {}) {
  const { t } = useI18n();
  const { config, updateConfig } = useLaunchContext();
  const [internalOpen, setInternalOpen] = useState(false);
  const [versions, setVersions] = useState<ParsedVersion[]>([]);
  const [loading, setLoading] = useState(false);
  const [mcSearchQuery, setMcSearchQuery] = useState("");
  const [versionSearchQuery, setVersionSearchQuery] = useState("");

  // 层级选择的状态
  const [step, setStep] = useState<Step>("mc");
  const [selectedMcVersion, setSelectedMcVersion] = useState<string | null>(null);

  const isControlled = controlledOpen !== undefined;
  const open = isControlled ? controlledOpen : internalOpen;
  const setOpen = (value: boolean) => {
    if (isControlled) {
      onOpenChange?.(value);
    } else {
      setInternalOpen(value);
    }
  };

  useEffect(() => {
    if (open) {
      loadVersions();
      setStep("mc");
      setSelectedMcVersion(null);
      setMcSearchQuery("");
      setVersionSearchQuery("");
    }
  }, [open, config.minecraftPath]);

  const loadVersions = async () => {
    if (!config.minecraftPath) {
      setVersions([]);
      return;
    }

    try {
      setLoading(true);
      const versionsPath = `${config.minecraftPath}/versions`;

      const instances = await invoke<ScannedInstance[]>("vm_scan_instances", {
        instancesPath: versionsPath,
      });

      const parsedList = instances.map(parsedVersionFromInstance);

      setVersions(parsedList);
    } catch (error) {
      console.error("Failed to load versions:", error);
      setVersions([]);
    } finally {
      setLoading(false);
    }
  };

  // 构建数据结构：按 mcVersion 组织，每个 mcVersion 下直接列出所有子版本
  const mcTree = useMemo<McVersionNode[]>(() => {
    const mcMap = new Map<string, ParsedVersion[]>();

    for (const v of versions) {
      if (!mcMap.has(v.mcVersion)) {
        mcMap.set(v.mcVersion, []);
      }
      mcMap.get(v.mcVersion)!.push(v);
    }

    // 转换为数组并排序
    return Array.from(mcMap.entries())
      .map(([mcVersion, subVersions]) => ({
        mcVersion,
        subVersions,
      }))
      .sort((a, b) => compareMcVersionDesc(a.mcVersion, b.mcVersion));
  }, [versions]);

  // 当前选中 MC 节点
  const currentMcNode = useMemo(
    () => mcTree.find((n) => n.mcVersion === selectedMcVersion) || null,
    [mcTree, selectedMcVersion]
  );

  // 当前版本列表
  const currentVersionList = useMemo(() => {
    if (!currentMcNode) return [];
    return currentMcNode.subVersions;
  }, [currentMcNode]);

  // 第一步：过滤 MC 版本（同时搜索子版本实例名）
  const filteredMcTree = useMemo(() => {
    const q = mcSearchQuery.toLowerCase();
    const wrapped = mcTree.map((n) => {
      const matchingInstances: ParsedVersion[] = [];
      if (q) {
        for (const inst of n.subVersions) {
          if (inst.name.toLowerCase().includes(q)) {
            matchingInstances.push(inst);
          }
        }
      }
      return { node: n, matchingInstances, matchesMc: q ? n.mcVersion.toLowerCase().includes(q) : true };
    });

    if (!q) return wrapped;

    return wrapped.filter((item) => item.matchesMc || item.matchingInstances.length > 0);
  }, [mcTree, mcSearchQuery]);

  // 第二步：过滤版本列表
  const filteredVersionList = useMemo(() => {
    if (!versionSearchQuery) return currentVersionList;
    const q = versionSearchQuery.toLowerCase();
    return currentVersionList.filter((v) =>
      v.name.toLowerCase().includes(q) || v.loaderVersion.toLowerCase().includes(q)
    );
  }, [currentVersionList, versionSearchQuery]);

  const handleSelectMcVersion = (mcVersion: string) => {
    setSelectedMcVersion(mcVersion);
    setVersionSearchQuery("");
    setStep("version");
  };

  const handleSelectVersion = (version: ParsedVersion) => {
    const isVanilla = version.loaderType === "vanilla";
    updateConfig({
      // 整合包目录名（如 PVZ_Survive）
      versionName: version.name,
      // 基础 Minecraft 版本（用于定位游戏 JAR）
      minecraftVersion: version.mcVersion,
      // 加载器类型：0=原版，1=modloader
      loadType: isVanilla ? "0" : "1",
      // modloader 文件夹名（如 PVZ_Survive），原版时为空
      loadName: isVanilla ? "" : version.name,
    });
    setOpen(false);
  };

  const goBack = () => {
    if (step === "version") {
      setStep("mc");
      setSelectedMcVersion(null);
      setVersionSearchQuery("");
    }
  };

  return (
    <Dialog open={open} onOpenChange={setOpen}>
      {!isControlled && (
        <DialogTrigger asChild>
          <Button
            variant="outline"
            className={cn(
              "w-full justify-between text-xs",
              compact ? "h-7 px-2" : "h-8"
            )}
          >
            <span className="truncate">
              {config.versionName || t("launch.versionSelector.selectAGameVersion")}
            </span>
            <ChevronDown className="size-3 ml-2 shrink-0" />
          </Button>
        </DialogTrigger>
      )}
      <DialogContent className="max-w-md max-h-[80vh] overflow-hidden">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <PackageOpen className="size-4 text-primary" />
            {t("launch.versionSelector.selectAGameVersion")}
          </DialogTitle>
        </DialogHeader>

        <div className="space-y-4 overflow-hidden">
          {/* 步骤标题 / 返回按钮 */}
          {step !== "mc" && (
            <div className="flex items-center gap-2 -mt-1">
              <Button
                variant="ghost"
                size="sm"
                onClick={goBack}
                className="h-7 px-2 text-xs"
              >
                <ChevronLeft className="size-3.5 mr-0.5" />
                {t("common.back")}
              </Button>
              <div className="text-xs text-muted-foreground">
                {step === "version" && (
                  <>
                    MC {t("launch.versionSelector.version")}:{" "}
                    <span className="font-medium text-foreground">
                      {selectedMcVersion}
                    </span>
                  </>
                )}
              </div>
            </div>
          )}

          {/* 搜索框（每步都显示） */}
          <VersionSelectorSearchBar
            step={step}
            mcSearchQuery={mcSearchQuery}
            versionSearchQuery={versionSearchQuery}
            setMcSearchQuery={setMcSearchQuery}
            setVersionSearchQuery={setVersionSearchQuery}
          />

          {/* 主内容区 */}
          <div className="max-h-96 overflow-y-auto overflow-x-hidden space-y-1">
            {loading ? (
              <div className="flex items-center justify-center py-12">
                <Loader2 className="size-6 animate-spin text-muted-foreground" />
              </div>
            ) : step === "mc" ? (
              filteredMcTree.length === 0 ? (
                <div className="flex flex-col items-center justify-center py-12 text-center">
                  <PackageOpen className="size-10 text-muted-foreground/40 mb-3" />
                  <p className="text-sm text-muted-foreground mb-1">
                    {mcSearchQuery ? t("launch.versionSelector.noMatchingVersionsFound") : t("launch.versionSidebar.noInstalledVersions")}
                  </p>
                  <p className="text-xs text-muted-foreground/60">
                    {t("launch.versionSidebar.installAGameVersionFromDownloads")}
                  </p>
                </div>
              ) : (
                filteredMcTree.map((item) => (
                  <McVersionListItem
                    key={item.node.mcVersion}
                    item={item}
                    mcSearchQuery={mcSearchQuery}
                    handleSelectMcVersion={handleSelectMcVersion}
                  />
                ))
              )
            ) : step === "version" ? (
              // 第二步：版本列表
              filteredVersionList.length > 0 ? (
                filteredVersionList.map((version) => {
                  const isSelected =
                    config.versionName === version.name &&
                    (version.loaderType === "vanilla"
                      ? config.loadType === "0"
                      : config.loadName === version.name);

                  return (
                    <VersionListItem
                      key={version.name}
                      version={version}
                      isSelected={isSelected}
                      handleSelectVersion={handleSelectVersion}
                    />
                  );
                })
              ) : (
                <div className="flex flex-col items-center justify-center py-12 text-center">
                  <PackageOpen className="size-10 text-muted-foreground/40 mb-3" />
                  <p className="text-sm text-muted-foreground">
                    {versionSearchQuery ? t("launch.versionSelector.noMatchingVersionsFound") : t("launch.versionSelector.noVersionsAvailable")}
                  </p>
                </div>
              )
            ) : null}
          </div>

          {/* 刷新按钮 */}
          <div className="flex justify-end gap-2 pt-2 border-t">
            <Button
              variant="outline"
              size="sm"
              onClick={loadVersions}
              disabled={loading}
            >
              {loading ? (
                <Loader2 className="size-3 animate-spin mr-1" />
              ) : (
                <PackageOpen className="size-3 mr-1" />
              )}
              {t("launch.versionSidebar.refreshList")}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
