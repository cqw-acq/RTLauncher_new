"use client";

import { Button } from "@/components/ui/button";
import type { MCSkinInfo } from "@/lib/auth";
import { Trash2, RefreshCw, Shirt } from "lucide-react";
import { cn } from "@/lib/utils";
import { normalizeTextureUrl } from "@/components/accounts/skin-cape-manager-helpers";

export function SkinList({
  skins,
  activeSkinId,
  busyAction,
  failedSkinIds,
  setFailedSkinIds,
  textureBase64Map,
  handleActivateSkin,
  handleDeleteSkin,
}: {
  skins: MCSkinInfo[];
  activeSkinId: string | undefined;
  busyAction: string | null;
  failedSkinIds: Record<string, boolean>;
  setFailedSkinIds: React.Dispatch<React.SetStateAction<Record<string, boolean>>>;
  textureBase64Map: Record<string, string>;
  handleActivateSkin: (skinId: string, variant: string) => Promise<void>;
  handleDeleteSkin: (skinId: string) => Promise<void>;
}) {
  return skins.length === 0 ? (
    <p className="text-center text-sm text-muted-foreground py-6">
      该账户暂无皮肤，请在上方上传或前往 minecraft.net 管理
    </p>
  ) : (
    <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-3">
      {skins.map((skin) => {
        const isActive = skin.id === activeSkinId;
        const isBusy = busyAction === `activate-${skin.id}` || busyAction === `delete-${skin.id}`;
        return (
          <div
            key={skin.id}
            className={cn(
              "rounded-lg border p-3 flex flex-col items-center gap-2 transition-all",
              isActive && "border-primary bg-primary/5 shadow-sm"
            )}
          >
            <div className="relative size-20 rounded-md bg-muted overflow-hidden border shadow-sm flex items-center justify-center">
              {!failedSkinIds[skin.id] ? (
                <img
                  src={textureBase64Map[skin.url] || normalizeTextureUrl(skin.url)}
                  alt=""
                  className="size-full object-contain"
                  onError={() => {
                    if (!textureBase64Map[skin.url]) {
                      setFailedSkinIds((prev) => ({ ...prev, [skin.id]: true }));
                    }
                  }}
                />
              ) : (
                <Shirt className="size-8 text-muted-foreground/50" />
              )}
              <div className="absolute inset-0 flex items-center justify-center opacity-0 hover:opacity-100 transition-opacity bg-black/20 pointer-events-none">
                <Shirt className="size-8 text-white/50" />
              </div>
            </div>
            <div className="text-xs text-center space-y-0.5 w-full">
              <p className="font-medium truncate">
                {skin.alias || "未命名"}
              </p>
              <p className="text-muted-foreground">
                {skin.variant}
              </p>
              {isActive && (
                <p className="text-primary text-[10px] font-semibold">
                  ● 当前使用
                </p>
              )}
            </div>
            <div className="flex gap-1 w-full">
              {!isActive && (
                <Button
                  size="sm"
                  variant="outline"
                  className="flex-1 text-xs"
                  onClick={() => handleActivateSkin(skin.id, skin.variant)}
                  disabled={busyAction !== null}
                >
                  {isBusy ? (
                    <RefreshCw className="size-3 animate-spin" />
                  ) : (
                    "使用"
                  )}
                </Button>
              )}
              <Button
                size="sm"
                variant="ghost"
                onClick={() => handleDeleteSkin(skin.id)}
                disabled={busyAction !== null}
                title="删除此皮肤"
              >
                <Trash2 className="size-3.5 text-muted-foreground hover:text-destructive" />
              </Button>
            </div>
          </div>
        );
      })}
    </div>
  );
}
