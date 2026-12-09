"use client";

import { Box, ChevronDown } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { useI18n } from "@/components/i18n/use-i18n";
import type { CategoryId, SearchHit } from "@/components/modpack/modpack-builder-utils";

// =============================================================================
// 搜索结果列表项
// =============================================================================

export function SearchResultItem({
  hit,
  activeHit,
  category,
  matchedVersion,
  openHit,
}: {
  hit: SearchHit;
  activeHit: SearchHit | null;
  category: CategoryId;
  matchedVersion: { id: string } | null;
  openHit: (hit: SearchHit) => void;
}) {
  const { t } = useI18n();

  return (
    <button
      onClick={() => openHit(hit)}
      className={`w-full text-left p-3 hover:bg-accent/50 transition-colors flex items-center gap-3 ${
        activeHit?.slug === hit.slug && activeHit?.source === hit.source
          ? "bg-accent/40"
          : ""
      }`}
    >
      {hit.iconUrl ? (
        // eslint-disable-next-line @next/next/no-img-element
        <img
          src={hit.iconUrl}
          alt=""
          className="w-10 h-10 rounded-lg object-cover bg-muted shrink-0"
          onError={(e) => {
            (e.currentTarget as HTMLImageElement).style.display = "none";
          }}
        />
      ) : (
        <div className="w-10 h-10 rounded-lg bg-muted shrink-0 flex items-center justify-center">
          <Box className="size-4 text-muted-foreground" />
        </div>
      )}
      <div className="min-w-0 flex-1">
        <div className="font-medium text-sm truncate">{hit.title}</div>
        <div className="text-xs text-muted-foreground truncate">
          {hit.description || "—"}
        </div>
        <div className="mt-1 flex items-center gap-2 text-xs text-muted-foreground flex-wrap">
          <Badge
            variant={hit.source === "modrinth" ? "default" : "outline"}
            className="text-[10px] py-0"
          >
            {hit.source}
          </Badge>
          <Badge variant="outline" className="text-[10px] py-0">
            {category === "modpack"
              ? `支持 ${hit.game_versions?.join(", ") || "未知 MC 版本"}`
              : `MC ${matchedVersion?.id}`}
          </Badge>
          <span>{hit.downloads?.toLocaleString()} {t("modpack.modpackBuilder.downloads")}</span>
          {hit.author && <span>· {hit.author}</span>}
        </div>
      </div>
      <span className="shrink-0 text-xs font-medium text-primary flex items-center gap-1">
        选择版本 <ChevronDown className="size-3.5" />
      </span>
    </button>
  );
}
