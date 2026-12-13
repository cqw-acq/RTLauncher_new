"use client";

import type React from "react";
import {
  UploadCloud,
  Loader2,
  CheckCircle2,
  AlertCircle,
  FolderOpen,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import type { InstallStatus } from "./modpacks-helpers";

interface ModpackDropZoneProps {
  dropRef: React.RefObject<HTMLDivElement | null>;
  dragOver: boolean;
  installStatus: InstallStatus;
  pickFileManually: () => Promise<void>;
  resetAll: () => void;
}

export function ModpackDropZone({
  dropRef,
  dragOver,
  installStatus,
  pickFileManually,
  resetAll,
}: ModpackDropZoneProps) {
  return (
    <div
      ref={dropRef}
      className={`relative rounded-2xl border-2 border-dashed transition-all ${
        dragOver
          ? "border-foreground bg-accent/30"
          : "border-border bg-card/30 hover:bg-accent/20"
      } p-8 flex flex-col items-center justify-center gap-3`}
    >
      <div className="flex size-14 items-center justify-center rounded-2xl bg-muted">
        {installStatus.kind === "parsing" ? (
          <Loader2 className="size-7 animate-spin text-foreground" />
        ) : installStatus.kind === "success" ? (
          <CheckCircle2 className="size-7 text-foreground" />
        ) : installStatus.kind === "error" ? (
          <AlertCircle className="size-7 text-foreground" />
        ) : (
          <UploadCloud className="size-7 text-foreground" />
        )}
      </div>

      <div className="text-center">
        <p className="text-sm font-medium">拖入整合包文件到这里</p>
        <p className="text-xs text-muted-foreground mt-1">
          支持 .mrpack (Modrinth) 和 .zip (CurseForge) 格式
        </p>
      </div>

      <div className="flex gap-2 mt-1">
        <Button
          size="sm"
          variant="outline"
          className="gap-1.5"
          onClick={pickFileManually}
        >
          <FolderOpen className="size-3.5" />
          <span className="text-xs">选择文件</span>
        </Button>
        {installStatus.kind !== "idle" && (
          <Button
            size="sm"
            variant="ghost"
            className="gap-1.5"
            onClick={resetAll}
          >
            <span className="text-xs">重置</span>
          </Button>
        )}
      </div>
    </div>
  );
}
