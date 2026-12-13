export interface ParsedModpackInfo {
  name: string;
  mc_version: string;
  loader_type: string;
  loader_version: string | null;
  source_file: string;
  file_size: number;
}

export interface CachedModpackEntry {
  name: string;
  mc_version: string;
  file_name: string;
  full_path: string;
  file_size: number;
  format: string;
}

export type InstallStatus =
  | { kind: "idle" }
  | { kind: "parsing" }
  | { kind: "parsed"; info: ParsedModpackInfo }
  | { kind: "success"; message: string; instanceName: string | null }
  | { kind: "error"; message: string };

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

export function loaderTypeLabel(t: string): string {
  const map: Record<string, string> = {
    vanilla: "原版",
    forge: "Forge",
    neoforge: "NeoForge",
    fabric: "Fabric",
    quilt: "Quilt",
    liteloader: "LiteLoader",
    optifine: "OptiFine",
  };
  return map[t] || t;
}

export function formatLabel(format: string): string {
  const map: Record<string, string> = {
    modrinth: "Modrinth",
    curseforge: "CurseForge",
    unknown: "未知格式",
  };
  return map[format] || format;
}
