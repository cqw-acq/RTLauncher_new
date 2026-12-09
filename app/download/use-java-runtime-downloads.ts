"use client";

import { useState, useMemo, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useDownloadManager } from "@/components/download/download-provider";
import type { TranslationKey } from "@/components/i18n/use-i18n";

/**
 * Java 下载 tab 的状态和逻辑。
 *
 * 必须在 DownloadPage 顶层调用，让状态留在页面这一层；
 * 放进按 tab 条件渲染的子组件里，切 tab 时列表和筛选会被重置。
 */
export function useJavaRuntimeDownloads(
  tab: string,
  t: (key: TranslationKey, values?: Record<string, string | number>) => string,
) {
  // Java 下载状态
  const [javaVersions, setJavaVersions] = useState<{ name: string; version: string }[]>([]);
  const [javaVersionsLoading, setJavaVersionsLoading] = useState(false);
  const [javaMessage, setJavaMessage] = useState<{ type: "success" | "error"; text: string } | null>(null);
  const [javaVersionFilter, setJavaVersionFilter] = useState<"all" | "jre" | "jdk">("all");
  const [javaSearchQuery, setJavaSearchQuery] = useState("");

  // Use download manager to track Java download tasks
  const { startJavaDownload, cancelDownload, tasks } = useDownloadManager();

  useEffect(() => {
    invoke<string>("get_java_download_dir").then(setJavaBasePath).catch(() => {});
  }, []);
  const [javaBasePath, setJavaBasePath] = useState("");

  const loadJavaVersions = async () => {
    setJavaVersionsLoading(true);
    try {
      const result = await invoke<{ name: string; version: string }[]>("get_java_versions");
      setJavaVersions(result);
    } catch (err) {
      setJavaMessage({ type: "error", text: t("download.failedToGetJavaVersions", { error: String(err) }) });
    } finally {
      setJavaVersionsLoading(false);
    }
  };

  // Load version list when switching to Java tab
  useEffect(() => {
    if (tab === "java" && javaVersions.length === 0 && !javaVersionsLoading) {
      loadJavaVersions();
    }
  }, [tab]);

  const handleJavaDownload = async (runtimeName: string) => {
    if (!javaBasePath) {
      setJavaMessage({ type: "error", text: t("download.downloadPathNotReady") });
      return;
    }
    setJavaMessage(null);
    try {
      const taskId = await startJavaDownload(runtimeName);
      const result = await invoke<{ message: string; java_path: string }>("download_java_runtime", {
        runtimeName,
        basePath: javaBasePath,
        taskId,
      });
      setJavaMessage({ type: "success", text: result.message });
      try {
        await invoke("validate_java_path", { javaPath: result.java_path });
      } catch { /* ignore */ }
    } catch (err) {
      setJavaMessage({ type: "error", text: t("download.downloadFailed", { error: String(err) }) });
    }
  };

  // Filter Java versions
  const filteredJavaVersions = useMemo(() => {
    return javaVersions.filter((v) => {
      if (javaSearchQuery &&
          !v.name.toLowerCase().includes(javaSearchQuery.toLowerCase()) &&
          !v.version.toLowerCase().includes(javaSearchQuery.toLowerCase())) {
        return false;
      }
      if (javaVersionFilter !== "all") {
        const isJre = v.name.toLowerCase().includes("jre") ||
                    v.name.toLowerCase().includes("jfx");
        if (javaVersionFilter === "jre" && !isJre) return false;
        if (javaVersionFilter === "jdk" && isJre) return false;
      }
      return true;
    });
  }, [javaVersions, javaVersionFilter, javaSearchQuery]);

  return {
    javaVersionFilter,
    setJavaVersionFilter,
    javaSearchQuery,
    setJavaSearchQuery,
    javaVersionsLoading,
    javaMessage,
    loadJavaVersions,
    handleJavaDownload,
    filteredJavaVersions,
    tasks,
  };
}

export type JavaRuntimeDownloads = ReturnType<typeof useJavaRuntimeDownloads>;
