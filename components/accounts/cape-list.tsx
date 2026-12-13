"use client";

import type { MCCapeInfo } from "@/lib/auth";
import { Sparkles } from "lucide-react";
import { cn } from "@/lib/utils";
import { normalizeTextureUrl } from "@/components/accounts/skin-cape-manager-helpers";

export function CapeList({
  capes,
  activeCapeId,
  busyAction,
  failedCapeIds,
  setFailedCapeIds,
  textureBase64Map,
  handleSetCape,
}: {
  capes: MCCapeInfo[];
  activeCapeId: string | undefined;
  busyAction: string | null;
  failedCapeIds: Record<string, boolean>;
  setFailedCapeIds: React.Dispatch<React.SetStateAction<Record<string, boolean>>>;
  textureBase64Map: Record<string, string>;
  handleSetCape: (capeId: string) => Promise<void>;
}) {
  return capes.length === 0 ? (
    <p className="text-center text-sm text-muted-foreground py-6">
      该账户暂无可用披风
    </p>
  ) : (
    <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-3">
      {capes.map((cape) => {
        const isActive = cape.id === activeCapeId;
        const isBusy = busyAction === `cape-${cape.id}`;
        return (
          <div
            key={cape.id}
            className={cn(
              "rounded-lg border p-3 flex flex-col items-center gap-2 transition-all cursor-pointer hover:shadow-md",
              isActive && "border-primary bg-primary/5 shadow-sm"
            )}
            onClick={() => handleSetCape(cape.id)}
          >
            <div className="relative size-20 rounded-md bg-muted overflow-hidden border shadow-sm flex items-center justify-center">
              {!failedCapeIds[cape.id] ? (
                <img
                  src={textureBase64Map[cape.url] || normalizeTextureUrl(cape.url)}
                  alt=""
                  className="size-full object-contain"
                  onError={() => {
                    if (!textureBase64Map[cape.url]) {
                      setFailedCapeIds((prev) => ({ ...prev, [cape.id]: true }));
                    }
                  }}
                />
              ) : (
                <Sparkles className="size-8 text-muted-foreground/50" />
              )}
            </div>
            <div className="text-xs text-center space-y-0.5 w-full">
              <p className="font-medium truncate">
                {cape.alias || "未命名"}
              </p>
              {isActive && (
                <p className="text-primary text-[10px] font-semibold">
                  ● 已装备
                </p>
              )}
              {isBusy && !isActive && (
                <p className="text-muted-foreground text-[10px]">
                  切换中...
                </p>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}
