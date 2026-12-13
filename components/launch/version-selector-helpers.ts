import type { TranslationKey } from "@/components/i18n/use-i18n";
import type { InstanceData } from "@/types";

// 使用 InstanceData 作为 ScannedInstance
export type ScannedInstance = InstanceData;

/** 解析后的版本信息 */
export interface ParsedVersion {
  name: string;           // 完整目录名
  mcVersion: string;      // MC 版本号 如 1.20.1
  majorVersion: string;   // MC大版本号 如 1.20 (用于分组)
  loaderType: string;     // 加载器类型：vanilla/fabric/forge/neoforge/optifine/liteloader/quilt
  loaderVersion: string;  // 加载器版本号 如 0.15.11
}

/** 层级数据结构 - 按MC完整版本分组 */
export interface McVersionNode {
  mcVersion: string;      // MC完整版本 如 1.20.1, 1.21.3, 26.1.2
  subVersions: ParsedVersion[];  // 该MC版本下的所有子版本（整合包）
}

export type Step = "mc" | "version";

/** 从目录名解析版本信息 */
function parseVersionDir(dirName: string): ParsedVersion {
  const lower = dirName.toLowerCase();

  // 检测加载器类型
  let loaderType: string = "vanilla";
  let loaderVersion = "";
  let mcVersion = dirName;
  let majorVersion = dirName;

  // 按优先级匹配（neoforge 要在 forge 之前检测，因为 neoforge 包含 forge）
  if (lower.includes("neoforge")) {
    loaderType = "neoforge";
  } else if (lower.includes("liteloader")) {
    loaderType = "liteloader";
  } else if (lower.includes("optifine")) {
    loaderType = "optifine";
  } else if (lower.includes("fabric")) {
    loaderType = "fabric";
  } else if (lower.includes("forge")) {
    loaderType = "forge";
  } else if (lower.includes("quilt")) {
    loaderType = "quilt";
  }

  // 提取 MC 版本号（与后端逻辑保持一致）
  mcVersion = extractMinecraftVersion(dirName);
  
  // 提取大版本号
  const versionParts = mcVersion.split(".");
  if (versionParts.length >= 2) {
    majorVersion = `${versionParts[0]}.${versionParts[1]}`;
  } else if (versionParts.length === 1) {
    // 处理单个数字版本，如 "26"
    majorVersion = versionParts[0];
  }

  if (loaderType !== "vanilla") {
      // 尝试从目录名中提取加载器版本号
      // 支持多种格式：1.20.1-fabric-0.15.11, fabric-loader-0.15.0-1.21.1, 1.21.1-OptiFine...
      const parts = dirName.split("-");

      // 优先基于已识别的 loaderType 提取 loaderVersion：
      // 在 parts 中查找包含 loader 关键字的位置（如 fabric / forge / neoforge / optifine / liteloader / quilt），
      // 若找到则取该位置及其后面的所有片段作为 loaderVersion；否则回退到之前的候选方案。
      const loaderTokens = ["neoforge", "liteloader", "optifine", "fabric", "forge", "quilt"];
      let loaderIndex = -1;
      for (let i = 0; i < parts.length; i++) {
        const p = parts[i].toLowerCase();
        if (loaderTokens.some((tok) => p.includes(tok))) {
          loaderIndex = i;
          break;
        }
      }
      if (loaderIndex !== -1) {
        // 排除 MC 版本片段
        const segs = parts.filter((p, idx) => {
          // 检查是否是 MC 版本片段
          const isMcVersion = /^\d+\.\d+(?:\.\d+)?$/.test(p) || /^\d{2}w\d{2}[a-z]$/.test(p) || /^\d+(\.\d+)?$/.test(p);
          return idx !== loaderIndex && !isMcVersion;
        });
        if (segs.length > 0) loaderVersion = segs.join("-");
      }
      // fallback: 如果仍未得到 loaderVersion，则使用除 MC 版本外的其他片段
      if (!loaderVersion) {
        const candidateLoaderParts = parts.filter((p) => {
          const isMcVersion = /^\d+\.\d+(?:\.\d+)?$/.test(p) || /^\d{2}w\d{2}[a-z]$/.test(p) || /^\d+(\.\d+)?$/.test(p);
          return !isMcVersion;
        });
        if (candidateLoaderParts.length > 0) loaderVersion = candidateLoaderParts.join("-");
      }
  }

  return {
    name: dirName,
    mcVersion,
    majorVersion,
    loaderType,
    loaderVersion: loaderVersion || dirName,
  };
}

/** 提取 Minecraft 版本号（与后端逻辑保持一致） */
function extractMinecraftVersion(name: string): string {
  // 模式 1：快照版本格式，如 25w42a, 24w12a
  const snapshotRe = /^\d{2}w\d{2}[a-z]$/;
  if (snapshotRe.test(name)) {
    return name;
  }

  // 模式 2：以数字开头，后面跟 . 和数字，即 "x.y.z" 或 "x.y" 格式
  const standardRe = /^(\d+\.\d+(?:\.\d+)?)/;
  const match = name.match(standardRe);
  if (match) {
    return match[1];
  }

  // 模式 3：名称可能同时包含加载器版本和 MC 版本。
  // 例如 fabric-loader-0.15.0-1.21.1 应选 1.21.1，而不是 0.15.0。
  const candidates = name.match(/\d+\.\d+(?:\.\d+)?/g) ?? [];
  const legacyRelease = candidates.find((candidate) => candidate.startsWith("1."));
  if (legacyRelease) {
    return legacyRelease;
  }
  const calendarRelease = [...candidates].reverse().find((candidate) => {
    const major = Number.parseInt(candidate.split(".")[0], 10);
    return major >= 20;
  });
  if (calendarRelease) {
    return calendarRelease;
  }

  // 模式 4：处理类似 "26.3-snapshot-5" 的格式
  const snapshotVerRe = /^(\d+\.\d+)-snapshot/;
  const snapshotMatch = name.match(snapshotVerRe);
  if (snapshotMatch) {
    return snapshotMatch[1];
  }

  // 模式 5：处理单个数字版本，如 "26" (用于新的快照格式)
  const singleVerRe = /^(\d+)(?:[-_.]|$)/;
  const singleMatch = name.match(singleVerRe);
  if (singleMatch) {
    const ver = singleMatch[1];
    const num = parseInt(ver, 10);
    // 只有当数字大于等于 20 时才认为是版本号（避免误判其他数字）
    if (num >= 20) {
      return ver;
    }
  }

  // fallback：原样返回
  return name;
}

/** 加载器类型的显示信息 */
export const LOADER_DISPLAY: Record<string, { label: TranslationKey; color: string; order: number }> = {
  vanilla:    { label: "launch.versionSelector.vanilla", color: "bg-green-500/10 text-green-600 dark:text-green-400", order: 0 },
  forge:      { label: "launch.versionSelector.forge", color: "bg-orange-500/10 text-orange-600 dark:text-orange-400", order: 1 },
  fabric:     { label: "launch.versionSelector.fabric", color: "bg-purple-500/10 text-purple-600 dark:text-purple-400", order: 2 },
  neoforge:   { label: "launch.versionSelector.neoForge", color: "bg-blue-500/10 text-blue-600 dark:text-blue-400", order: 3 },
  quilt:      { label: "launch.versionSelector.quilt", color: "bg-pink-500/10 text-pink-600 dark:text-pink-400", order: 4 },
  optifine:   { label: "launch.versionSelector.optiFine", color: "bg-cyan-500/10 text-cyan-600 dark:text-cyan-400", order: 5 },
  liteloader: { label: "launch.versionSelector.liteLoader", color: "bg-yellow-500/10 text-yellow-600 dark:text-yellow-400", order: 6 },
};

export function parsedVersionFromInstance(instance: ScannedInstance): ParsedVersion {
  const fromName = parseVersionDir(instance.name);
  const detectedLoader = instance.loader.trim().toLowerCase();
  const loaderType = Object.prototype.hasOwnProperty.call(LOADER_DISPLAY, detectedLoader)
    ? detectedLoader
    : fromName.loaderType;

  // 如果 minecraft_version 是 "0.0.0" 或无效值，使用从目录名解析的版本
  const mcVersion = instance.minecraft_version && instance.minecraft_version !== "0.0.0"
    ? instance.minecraft_version
    : fromName.mcVersion;

  // 提取大版本号（保持向后兼容）
  const versionParts = mcVersion.split(".");
  const majorVersion = versionParts.length >= 2 
    ? `${versionParts[0]}.${versionParts[1]}`
    : fromName.majorVersion;

  return {
    name: instance.name,
    mcVersion,
    majorVersion,
    loaderType,
    loaderVersion:
      fromName.loaderType === loaderType && fromName.loaderVersion !== instance.name
        ? fromName.loaderVersion
        : instance.name,
  };
}

/** 比较两个 MC 版本号，返回正表示 a > b，负表示 a < b（降序用） */
export function compareMcVersionDesc(a: string, b: string): number {
  const parseNum = (s: string) => {
    const parts = s.split(".").map((p) => {
      const n = parseInt(p, 10);
      return isNaN(n) ? 0 : n;
    });
    while (parts.length < 3) parts.push(0);
    return parts.slice(0, 3);
  };
  const pa = parseNum(a);
  const pb = parseNum(b);
  for (let i = 0; i < 3; i++) {
    if (pa[i] !== pb[i]) return pb[i] - pa[i];
  }
  return 0;
}
