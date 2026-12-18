"use client";

import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useLaunchContext } from "@/components/launch/launch-provider";
import { useInstances } from "@/hooks/use-instances";
import {
  currentIsolationRevision,
  subscribeIsolationChanged,
} from "@/hooks/instance-path-events";
import type { InstanceData } from "@/types";

const ensuredInstanceDirs = new Set<string>();
const pendingInstanceDirEnsures = new Map<string, Promise<void>>();

function ensureInstanceDirs(instanceDir: string): Promise<void> {
  if (ensuredInstanceDirs.has(instanceDir)) {
    return Promise.resolve();
  }

  const pending = pendingInstanceDirEnsures.get(instanceDir);
  if (pending) return pending;

  const request = invoke("vm_ensure_instance_dirs", { instanceDir })
    .then(() => {
      ensuredInstanceDirs.add(instanceDir);
    })
    .finally(() => {
      pendingInstanceDirEnsures.delete(instanceDir);
    });

  pendingInstanceDirEnsures.set(instanceDir, request);
  return request;
}

/** 后端 resolve_game_directory_cmd 的返回 */
export interface GameDirectoryResolution {
  dir: string;
  isolation: "isolated" | "shared" | "confirm" | "unknown";
  name: string;
  needsConfirm: boolean;
  /** 需要确认的原因：custom = 外部启动器指定了别的目录；content = 目录里有内容 */
  confirmReason: "" | "custom" | "content";
}

type Resolution = GameDirectoryResolution & { key: string };

export interface InstancePathInfo {
  /** 实际游戏目录：隔离时是 <minecraftPath>/versions/<name>，否则是 .minecraft 根目录；解析完成前为 undefined */
  instanceDir: string | undefined;
  /** 隔离状态：isolated / shared / confirm（外部自定义目录）/ unknown（没有显式标记） */
  isolation: "isolated" | "shared" | "confirm" | "unknown" | undefined;
  /** 目录是否已经解析完成（未完成时不要把 instanceDir 当真实路径用） */
  resolved: boolean;
  /** 解析目录时的错误（成功或未选版本时为 null） */
  resolveError: string | null;
  /** 需要用户在启动前确认一次隔离方式 */
  needsConfirm: boolean;
  /** 当前选中的实例（仅当启动配置中确实选中且能匹配到已安装实例时才非空） */
  selectedInstance: InstanceData | null;
  /** 实例文件夹名（用于拼接子目录） */
  instanceFolderName: string | undefined;
  /** .minecraft 根目录 */
  minecraftPath: string;
  loading: boolean;
  error: string | null;
  /** 配置是否已加载完成 */
  configLoaded: boolean;
}

/** 从版本文件夹名称中提取原始 Minecraft 版本号 */
function extractMcVersion(name: string): string {
  // 匹配 "x.y.z" 或 "x.y" 格式
  const match = name.match(/\d+\.\d+(?:\.\d+)?/);
  return match ? match[0] : name;
}

/** 从文件夹名中推断加载器类型（返回前端可显示的字符串） */
function inferLoaderFromFolderName(name: string): string {
  const lower = name.toLowerCase();
  if (lower.includes("optifine")) return "OptiFine";
  if (lower.includes("neoforge") || lower.includes("neoforged")) return "NeoForge";
  if (lower.includes("fabric")) return "Fabric";
  if (lower.includes("quilt")) return "Quilt";
  if (lower.includes("forge")) return "Forge";
  if (lower.includes("liteloader")) return "LiteLoader";
  return "Vanilla";
}

/** 从 LaunchContext 和 useInstances 合并出当前实例目录信息 */
export function useInstancePath(): InstancePathInfo {
  const { config, configLoaded } = useLaunchContext();

  const instancesPath = config.minecraftPath
    ? `${config.minecraftPath}/versions`
    : undefined;

  const { instances, loading, error } = useInstances(instancesPath);

  // 关键修复：
  // version-selector-dialog 设置 config.versionName 为纯版本号（如 "1.21.1"），
  // config.loadName 为完整文件夹名（如 "1.21.1-neoforge-4.0.1.20"）。
  // 而 instance.name 是版本文件夹名（如 "1.21.1-neoforge-4.0.1.20"）。
  // 所以优先用 config.loadName 匹配，其次用 config.versionName 匹配。
  const selectedInstance = useMemo(() => {
    if (!instances || instances.length === 0) return null;

    // 方案1：如果 loadName 非空且能找到匹配项
    if (config.loadName) {
      const match = instances.find((i) => i.name === config.loadName);
      if (match) return match;
    }

    // 方案2：用 versionName 精确匹配
    const match = instances.find((i) => i.name === config.versionName);
    if (match) return match;

    // 方案3：用 versionName 前缀匹配（例如 versionName="1.21.1" 匹配 name="1.21.1-neoforge-4.0.1.20"）
    if (config.versionName) {
      const prefixMatch = instances.find((i) =>
        i.name === config.versionName || i.name.startsWith(`${config.versionName}-`)
      );
      if (prefixMatch) return prefixMatch;
    }

    // 没有任何与配置匹配的实例：保持 null，
    // 避免把第一个实例冒充成“当前选中实例”，否则首页会与启动设置界面显示的版本不一致。
    return null;
  }, [instances, config.loadName, config.versionName]);

  // 计算实例文件夹名：优先从 selectedInstance 获取，其次用 config.loadName，最后用 config.versionName
  const instanceFolderName = selectedInstance?.name
    ?? (config.loadName || undefined)
    ?? (config.versionName || undefined);

  // 实际游戏目录由后端统一判定（显式隔离标记），页面和启动侧共用同一份输入，
  // 避免两边各自按名字拼路径、指向不同目录 (PR #106 cqw-acq important 3)
  const [resolution, setResolution] = useState<Resolution | null>(null);

  // 隔离标记变化后要重新解析，否则已挂载的页面会一直读旧目录
  // (PR #106 cqw-acq nit 4)
  const [revision, setRevision] = useState(currentIsolationRevision);

  useEffect(() => subscribeIsolationChanged(() => setRevision(currentIsolationRevision())), []);

  // 没有选中版本时不要去问后端：否则会拿到 .minecraft 根目录，
  // 资源页会直接列出并操作根目录的内容 (PR #106 cqw-acq nit 5)
  const hasVersion = Boolean(config.versionName || config.loadName);

  const resolveKey = [
    config.minecraftPath,
    config.versionName,
    config.loadType,
    config.loadName,
    String(revision),
  ].join("|");

  // 只有输入完全匹配的解析结果才算数；解析完成前 instanceDir 保持 undefined，
  // 避免把文件写进占位目录 (PR #106 cqw-acq nit 1 / nit 2)
  const current = resolution && resolution.key === resolveKey ? resolution : null;
  const instanceDir = current?.dir;

  const [resolveError, setResolveError] = useState<{ key: string; message: string } | null>(null);
  const currentError = resolveError?.key === resolveKey ? resolveError.message : null;

  useEffect(() => {
    if (!config.minecraftPath || !hasVersion) return;
    let cancelled = false;
    invoke<GameDirectoryResolution>("resolve_game_directory_cmd", {
      minecraftPath: config.minecraftPath,
      versionName: config.versionName || "",
      loadType: config.loadType || "0",
      loadName: config.loadName || "",
    })
      .then((result) => {
        if (cancelled) return;
        setResolveError(null);
        setResolution(result ? { key: resolveKey, ...result } : null);
      })
      .catch((err) => {
        if (!cancelled) {
          setResolution(null);
          setResolveError({ key: resolveKey, message: String(err) });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [
    resolveKey,
    hasVersion,
    config.minecraftPath,
    config.versionName,
    config.loadType,
    config.loadName,
  ]);

  useEffect(() => {
    // 等待扫描确认实例后再创建标准目录；否则首页与目标页面会在路由
    // 切换期间同时对同一目录发起写入请求。
    if (instanceDir && selectedInstance) {
      ensureInstanceDirs(instanceDir).catch((e) =>
        console.warn("ensure_instance_dirs failed:", e)
      );
    }
  }, [instanceDir, selectedInstance]);

  return {
    instanceDir,
    isolation: current?.isolation,
    // 没选版本或没配游戏目录时不需要解析，算已完成，页面照旧提示未配置；
    // 解析失败也算结束，避免页面一直转圈 (PR #106 cqw-acq nit 6 / nit 8)
    resolved: !hasVersion || !config.minecraftPath || !!current || !!currentError,
    resolveError: currentError,
    needsConfirm: current?.needsConfirm ?? false,
    selectedInstance,
    instanceFolderName,
    minecraftPath: config.minecraftPath,
    loading,
    error,
    configLoaded,
  };
}

/** 从实例或配置中提取 Minecraft 版本号 */
export function getMcVersion(
  selectedInstance: InstanceData | null,
  configVersionName: string | undefined,
): string | undefined {
  // 优先使用 selectedInstance 的 minecraft_version 字段
  if (selectedInstance?.minecraft_version) {
    return selectedInstance.minecraft_version;
  }
  // fallback：从 config.versionName 提取
  if (configVersionName) {
    return extractMcVersion(configVersionName);
  }
  return undefined;
}

/** 从实例或配置中推断 Mod Loader 类型（前端字符串表示） */
export function getModLoader(
  selectedInstance: InstanceData | null,
  configLoadType: string,
  configLoadName: string | undefined,
  configVersionName: string | undefined,
): string | undefined {
  // 优先从 config.loadName 推断（用户在版本选择对话框中明确选择的，最准确）
  if (configLoadType !== "0" && configLoadName) {
    const inferred = inferLoaderFromFolderName(configLoadName);
    if (inferred !== "Vanilla") {
      return inferred;
    }
  }

  // 其次使用 selectedInstance 的 loader 字段
  if (selectedInstance?.loader && selectedInstance.loader !== "Vanilla") {
    return selectedInstance.loader;
  }

  // 从 config.versionName 推断（最后手段）
  if (configVersionName) {
    const inferred = inferLoaderFromFolderName(configVersionName);
    if (inferred !== "Vanilla") {
      return inferred;
    }
  }

  return undefined;
}