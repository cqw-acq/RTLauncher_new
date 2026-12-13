"use client";

import { CheckCircle2, ChevronDown } from "lucide-react";
import { motion } from "framer-motion";
import { cn } from "@/lib/utils";
import { useI18n } from "@/components/i18n/use-i18n";
import { LoaderIcon, inferLoaderKind, type LoaderKind } from "@/components/launch/loader-icon";
import { LOADER_DISPLAY, type McVersionNode, type ParsedVersion } from "./version-selector-helpers";

interface McVersionListItemProps {
  item: { node: McVersionNode; matchingInstances: ParsedVersion[] };
  mcSearchQuery: string;
  handleSelectMcVersion: (mcVersion: string) => void;
}

/** 第一步：MC 版本列表项 */
export function McVersionListItem({ item, mcSearchQuery, handleSelectMcVersion }: McVersionListItemProps) {
  const { t } = useI18n();
  const node = item.node;
  const totalCount = node.subVersions.length;

  return (
    <motion.button
      onClick={() => handleSelectMcVersion(node.mcVersion)}
      className={cn(
        "w-full flex items-center gap-3 rounded-lg p-3 transition-colors text-left",
        "hover:bg-accent/50"
      )}
      whileHover={{ scale: 1.01 }}
      whileTap={{ scale: 0.99 }}
    >
      <LoaderIcon kind="vanilla" className="size-6 shrink-0" />

      <div className="flex-1 min-w-0 overflow-hidden">
        <div className="font-medium text-sm truncate">
          {node.mcVersion}
        </div>
        {mcSearchQuery && item.matchingInstances.length > 0 ? (
          <div className="text-[11px] text-muted-foreground/70 mt-1 flex flex-wrap gap-1">
            {item.matchingInstances.slice(0, 5).map((inst) => (
              <span
                key={inst.name}
                className="inline-block px-1.5 py-0.5 rounded bg-accent/60 text-foreground/80 truncate max-w-[120px]"
              >
                {inst.name}
              </span>
            ))}
            {item.matchingInstances.length > 5 && (
              <span className="text-muted-foreground/50">
                +{item.matchingInstances.length - 5}
              </span>
            )}
          </div>
        ) : (
          <div className="text-[11px] text-muted-foreground/70 mt-1">
            {t("launch.versionSelector.totalCountSubversions", { totalCount: totalCount })}
          </div>
        )}
      </div>

      <ChevronDown className="size-4 shrink-0 text-muted-foreground rotate-[-90deg]" />
    </motion.button>
  );
}

interface VersionListItemProps {
  version: ParsedVersion;
  isSelected: boolean;
  handleSelectVersion: (version: ParsedVersion) => void;
}

/** 第二步：版本列表项 */
export function VersionListItem({ version, isSelected, handleSelectVersion }: VersionListItemProps) {
  const { t } = useI18n();
  const display = LOADER_DISPLAY[version.loaderType];

  return (
    <motion.button
      onClick={() => handleSelectVersion(version)}
      className={cn(
        "w-full flex items-center gap-3 rounded-lg p-3 transition-colors text-left",
        "hover:bg-accent/50",
        isSelected && "bg-accent text-accent-foreground"
      )}
      whileHover={{ scale: 1.01 }}
      whileTap={{ scale: 0.99 }}
    >
      {isSelected ? (
        <div className="shrink-0 flex items-center">
          <CheckCircle2 className="size-4 shrink-0 text-primary" />
        </div>
      ) : (
        <LoaderIcon
          kind={inferLoaderKind(version.loaderType) as LoaderKind}
          className="size-6 shrink-0"
        />
      )}

      <div className="flex-1 min-w-0 overflow-hidden">
        <div className="font-medium text-sm truncate">
          {version.name}
        </div>
        <div className="flex items-center gap-2 text-xs text-muted-foreground mt-0.5">
          {version.loaderType !== "vanilla" && (
            <span className="text-[11px] text-muted-foreground/80">
              {t("launch.versionSelector.loaderVersion")}: {version.loaderVersion}
            </span>
          )}
          <span
            className={cn(
              "px-1.5 py-0.5 rounded text-[10px] font-medium",
              display?.color ||
                "bg-gray-500/10 text-gray-600 dark:text-gray-400"
            )}
          >
            {display ? t(display.label) : version.loaderType}
          </span>
        </div>
      </div>
    </motion.button>
  );
}
