"use client";

import { Search } from "lucide-react";
import { Input } from "@/components/ui/input";
import { useI18n } from "@/components/i18n/use-i18n";
import type { Step } from "./version-selector-helpers";

interface VersionSelectorSearchBarProps {
  step: Step;
  mcSearchQuery: string;
  versionSearchQuery: string;
  setMcSearchQuery: (value: string) => void;
  setVersionSearchQuery: (value: string) => void;
}

/** 搜索框（每步都显示） */
export function VersionSelectorSearchBar({
  step,
  mcSearchQuery,
  versionSearchQuery,
  setMcSearchQuery,
  setVersionSearchQuery,
}: VersionSelectorSearchBarProps) {
  const { t } = useI18n();

  return (
    <div className="relative">
      <Search className="absolute left-3 top-1/2 -translate-y-1/2 size-4 text-muted-foreground" />
      <Input
        placeholder={
          step === "mc"
            ? t("launch.versionSelector.searchVanillaVersions")
            : t("launch.versionSelector.searchVersions")
        }
        value={
          step === "mc"
            ? mcSearchQuery
            : versionSearchQuery
        }
        onChange={(e) => {
          if (step === "mc") setMcSearchQuery(e.target.value);
          else setVersionSearchQuery(e.target.value);
        }}
        className="pl-9 text-xs"
      />
    </div>
  );
}
