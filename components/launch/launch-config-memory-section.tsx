"use client";

import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Button } from "@/components/ui/button";
import type { LaunchConfig } from "@/types";
import { useI18n } from "@/components/i18n/use-i18n";

/** 最大内存 */
export function MaxMemorySection({
  config,
  updateConfig,
  totalMB,
  availableMB,
  recommendedMB,
}: {
  config: LaunchConfig;
  updateConfig: (patch: Partial<LaunchConfig>) => void;
  totalMB: number;
  availableMB: number;
  recommendedMB: number;
}) {
  const { t } = useI18n();
  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between">
        <Label className="text-xs text-muted-foreground">
          {t("launch.config.maximumMemory")} (MB)
        </Label>
        {totalMB > 0 && (
          <div className="flex items-center gap-2 text-[10px] text-muted-foreground">
            <span>{t("launch.config.systemTotal")} <span className="text-foreground font-medium">{totalMB >= 1024 ? `${(totalMB / 1024).toFixed(1)} GB` : `${totalMB} MB`}</span></span>
            {availableMB > 0 && (
              <>
                <span className="text-muted-foreground/40">·</span>
                <span>{t("launch.config.available")} <span className="text-foreground font-medium">{availableMB >= 1024 ? `${(availableMB / 1024).toFixed(1)} GB` : `${availableMB} MB`}</span></span>
              </>
            )}
          </div>
        )}
      </div>
      {totalMB > 0 && availableMB > 0 && (() => {
        const percentage = Math.min(100, (Number(config.maxMemory) / availableMB) * 100);
        return (
          <div className="w-full h-1 rounded-full bg-muted overflow-hidden">
            <div
              className="h-full rounded-full bg-primary/40 transition-all"
              style={{ width: `${percentage}%` }}
            />
          </div>
        );
      })()}
      <div className="flex items-center gap-3">
        <input
          type="range"
          min={1024}
          max={availableMB > 0 ? Math.max(1024, availableMB) : totalMB > 0 ? Math.max(1024, Math.floor(totalMB * 0.75)) : 32768}
          step={1}
          value={Number(config.maxMemory) || 4096}
          onChange={(e) => updateConfig({ maxMemory: e.target.value })}
          className="flex-1 h-1.5 accent-primary cursor-pointer"
        />
        <Input
          type="number"
          value={config.maxMemory}
          onChange={(e) => updateConfig({ maxMemory: e.target.value })}
          className="w-20 text-xs h-8 text-center"
          min={512}
          max={availableMB > 0 ? availableMB : 65536}
        />
        <Button
          variant="outline"
          size="sm"
          className="shrink-0 h-8 px-3 text-[10px] gap-1"
          disabled={recommendedMB === 0}
          onClick={() => {
            if (recommendedMB > 0) {
              updateConfig({ maxMemory: String(recommendedMB) });
            }
          }}
        >
          {t("launch.config.autoAllocate")}
          {recommendedMB > 0 && (
            <span className="text-[9px] text-muted-foreground/70">
              {recommendedMB >= 1024 ? `${(recommendedMB / 1024).toFixed(1)}GB` : `${recommendedMB}MB`}
            </span>
          )}
        </Button>
      </div>
      <p className="text-[10px] text-muted-foreground">
        {t("launch.config.recommended5075OfAvailableMemory")}
        {availableMB > 0 && (() => {
          return (
            <span className="ml-1 text-muted-foreground/60">
              {t("launch.config.valueValue2MbRecommendedRecommendedMbMb", { value: Math.round(availableMB * 0.5), value2: Math.round(availableMB * 0.75), recommendedMb: recommendedMB })}
            </span>
          );
        })()}
      </p>
    </div>
  );
}
