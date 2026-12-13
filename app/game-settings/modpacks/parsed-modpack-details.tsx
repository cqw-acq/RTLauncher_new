"use client";

import { FileArchive, Play, HardDrive } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import {
  formatSize,
  loaderTypeLabel,
  type InstallStatus,
} from "./modpacks-helpers";

interface ParsedModpackDetailsProps {
  installStatus: Extract<InstallStatus, { kind: "parsed" }>;
  handleInstall: (path: string) => Promise<void>;
  handleCacheAndInstall: (path: string) => Promise<void>;
}

export function ParsedModpackDetails({
  installStatus,
  handleInstall,
  handleCacheAndInstall,
}: ParsedModpackDetailsProps) {
  return (
    <>
      <div className="flex items-start gap-3">
        <div className="flex size-9 items-center justify-center rounded-lg bg-muted shrink-0">
          <FileArchive className="size-4.5 text-foreground" />
        </div>
        <div className="flex-1 min-w-0">
          <h2 className="text-sm font-semibold truncate">
            {installStatus.info.name}
          </h2>
          <div className="flex flex-wrap items-center gap-1.5 mt-1.5">
            <Badge variant="secondary" className="text-[10px]">
              MC {installStatus.info.mc_version}
            </Badge>
            <Badge variant="secondary" className="text-[10px]">
              {loaderTypeLabel(installStatus.info.loader_type)}
              {installStatus.info.loader_version && ` ${installStatus.info.loader_version}`}
            </Badge>
            <Badge variant="outline" className="text-[10px]">
              {formatSize(installStatus.info.file_size)}
            </Badge>
          </div>
          <p className="text-[11px] text-muted-foreground mt-2 break-all">
            {installStatus.info.source_file}
          </p>
        </div>
      </div>
      <div className="flex gap-2 pt-1">
        <Button
          size="sm"
          variant="default"
          className="gap-1.5"
          onClick={() => handleInstall(installStatus.info.source_file)}
        >
          <Play className="size-3.5" />
          <span className="text-xs">下载并安装整合包</span>
        </Button>
        <Button
          size="sm"
          variant="outline"
          className="gap-1.5"
          onClick={() => handleCacheAndInstall(installStatus.info.source_file)}
        >
          <HardDrive className="size-3.5" />
          <span className="text-xs">保存到缓存</span>
        </Button>
      </div>
    </>
  );
}
