"use client";

import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useAccountContext } from "@/components/accounts/account-provider";
import type { GameDirectoryResolution } from "@/hooks/use-instance-path";
import { notifyIsolationChanged } from "@/hooks/instance-path-events";
import {
  IsolationConfirmDialog,
  type IsolationChoice,
} from "@/components/launch/isolation-confirm-dialog";
import { isTauriRuntime } from "@/lib/tauri-runtime";
import { log4jParser } from "@/components/launch/log4j-progress-parser";
import { useI18n } from "@/components/i18n/use-i18n";
import { analyzeLaunchLogs } from "@/components/launch/launch-analyzer";
import type {
  LaunchAnalysisReport,
  LaunchConfig,
  LaunchLogEntry,
  LaunchProgress,
  LaunchStatus,
} from "@/types";

/** 默认启动配置 */
export const DEFAULT_INITIAL_JVM_ARGS = `-XX:+UnlockExperimentalVMOptions
-XX:+DisableExplicitGC
-XX:MaxGCPauseMillis=200
-Dfml.ignorePatchDiscrepancies=true
-Dfml.ignoreInvalidMinecraftCertificates=true
-Duser.language=zh
-Duser.country=CN
-Dminecraft.api.env=production
-Dminecraft.api.location=https://api.minecraftservices.com/
-Dfml.readTimeout=180
-Dio.netty.allocator.type=unpooled`;

/**
 * 启动准备阶段（检测/下载 Java、构建参数）被 kill_game_process 取消时，
 * launch_game 以此文案拒绝。须与 src-tauri/src/handler/launcher/process.rs
 * 的 LAUNCH_CANCELLED_MESSAGE 保持一致。
 */
export const LAUNCH_CANCELLED_MESSAGE = "启动已取消";

/** 判断 launch_game 的错误是否为用户主动取消，而非启动失败。按前缀匹配，后端追加说明也能识别。 */
export function isLaunchCancelledError(message: string): boolean {
  return message.trim().startsWith(LAUNCH_CANCELLED_MESSAGE);
}

const DEFAULT_LAUNCH_CONFIG: LaunchConfig = {
  minecraftPath: "",
  javaPath: "",
  wrapperPath: "",
  maxMemory: "2048",
  versionName: "",
  minecraftVersion: "",
  loadType: "0",
  loadName: "",
  playerName: "",
  authToken: "",
  uuid: "",
  windowWidth: "873",
  windowHeight: "486",
  authlibInjectorPath: "",
  yggdrasilApi: "",
  prefetchedData: "",
  customJvmArgs: DEFAULT_INITIAL_JVM_ARGS,
};

interface LaunchContextValue {
  config: LaunchConfig;
  updateConfig: (patch: Partial<LaunchConfig>) => void;
  status: LaunchStatus;
  logs: LaunchLogEntry[];
  errorMessage: string | null;
  launchGame: (overrides?: Partial<LaunchConfig>) => Promise<void>;
  cancelLaunch: () => Promise<void>;
  clearLogs: () => void;
  lastCommandArgs: string | null;
  lastLaunchTime: string | null;
  configLoaded: boolean;
  progress: LaunchProgress | null;
  launchStartedAt: number | null;
  launchEndedAt: number | null;
  lastExitCode: number | null;
  generateReport: () => LaunchAnalysisReport;
  exportLaunchReport: () => Promise<string>;
}

const LaunchContext = createContext<LaunchContextValue | null>(null);

export function useLaunchContext() {
  const ctx = useContext(LaunchContext);
  if (!ctx) {
    throw new Error("useLaunchContext must be used within LaunchProvider");
  }
  return ctx;
}

export function LaunchProvider({ children }: { children: React.ReactNode }) {
  const { t, language } = useI18n();
  const [config, setConfig] = useState<LaunchConfig>(DEFAULT_LAUNCH_CONFIG);
  const [configLoaded, setConfigLoaded] = useState(false);
  const [status, setStatus] = useState<LaunchStatus>("idle");
  const [logs, setLogs] = useState<LaunchLogEntry[]>([]);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [lastCommandArgs, setLastCommandArgs] = useState<string | null>(null);
  const [lastLaunchTime, setLastLaunchTime] = useState<string | null>(null);
  const [progress, setProgress] = useState<LaunchProgress | null>(null);
  const [launchStartedAt, setLaunchStartedAt] = useState<number | null>(null);
  const [launchEndedAt, setLaunchEndedAt] = useState<number | null>(null);
  const [lastExitCode, setLastExitCode] = useState<number | null>(null);
  const logIdRef = useRef(0);
  const gameFullyStartedRef = useRef(false);
  const isolationPromptRef = useRef<((choice: IsolationChoice) => void) | null>(null);
  const [isolationPrompt, setIsolationPrompt] = useState<{
    name: string;
    reason: "custom" | "content";
  } | null>(null);
  // 每次启动一个递增编号：取消或新启动都会让它失效，后续步骤核对编号
  // (PR #106 cqw-acq nit)
  const launchSeqRef = useRef(0);

  /** 弹窗等待用户选隔离方式，取消时返回 "cancel"；已有待答弹窗时返回 null 表示拒绝这次启动 */
  const askIsolation = useCallback(
    (instanceName: string, reason: "custom" | "content") => {
      if (isolationPromptRef.current) {
        // 上一次启动还在等用户选，不能把它的 resolver 顶掉
        return null;
      }
      setIsolationPrompt({ name: instanceName, reason });
      return new Promise<IsolationChoice>((resolve) => {
        isolationPromptRef.current = resolve;
      });
    },
    []
  );

  const handleIsolationChoice = useCallback((choice: IsolationChoice) => {
    setIsolationPrompt(null);
    isolationPromptRef.current?.(choice);
    isolationPromptRef.current = null;
  }, []);


  // 本地配置先恢复，使首屏不必等待原生 I/O；原生路径查询完成后再无缝合并。
  useEffect(() => {
    let cancelled = false;
    let savedConfig: Partial<LaunchConfig> = {};
    try {
      const saved = localStorage.getItem("rtl-launch-config");
      if (saved) savedConfig = JSON.parse(saved);
      const savedTime = localStorage.getItem("rtl-last-launch-time");
      if (savedTime) setLastLaunchTime(savedTime);
    } catch { /* ignore */ }

    let nativePathsResolved = false;
    let localConfigApplied = false;

    const tryMarkLoaded = () => {
      // 两个阶段都完成后才标记 configLoaded=true：
      // 1) localStorage 配置应用
      // 2) Tauri 原生返回的路径配置应用（或失败也视为完成）
      if (!cancelled && localConfigApplied && nativePathsResolved) {
        setConfigLoaded(true);
      }
    };

    queueMicrotask(() => {
      if (cancelled) return;
      setConfig((prev) => ({ ...prev, ...savedConfig }));
      localConfigApplied = true;
      tryMarkLoaded();
    });

    void invoke<{
      selected_java_path: string;
      selected_minecraft_path: string;
    }>("get_launcher_paths_config")
      .then((pathsCfg) => {
        if (cancelled) return;
        setConfig((prev) => ({
          ...prev,
          ...(pathsCfg.selected_java_path ? { javaPath: pathsCfg.selected_java_path } : {}),
          ...(pathsCfg.selected_minecraft_path ? { minecraftPath: pathsCfg.selected_minecraft_path } : {}),
        }));
      })
      .catch(() => {})
      .finally(() => {
        nativePathsResolved = true;
        tryMarkLoaded();
      });
    return () => { cancelled = true; };
  }, []);

  const { selectedProfile } = useAccountContext();

  const MAX_LOG_ENTRIES = 500;

  const addLog = useCallback(
    (level: LaunchLogEntry["level"], message: string) => {
      const entry: LaunchLogEntry = {
        id: ++logIdRef.current,
        timestamp: new Date().toLocaleTimeString(),
        level,
        message,
      };
      setLogs((prev) => {
        const next = [...prev, entry];
        return next.length > MAX_LOG_ENTRIES ? next.slice(-MAX_LOG_ENTRIES) : next;
      });
    },
    []
  );

  const updateConfig = useCallback((patch: Partial<LaunchConfig>) => {
    setConfig((prev) => {
      const next = { ...prev, ...patch };
      // 持久化到 localStorage
      try {
        localStorage.setItem("rtl-launch-config", JSON.stringify(next));
      } catch {
        // ignore
      }
      return next;
    });
  }, []);

  const clearLogs = useCallback(() => {
    setLogs([]);
    logIdRef.current = 0;
  }, []);

  // 监听游戏日志事件（来自 Minecraft log4j stdout/stderr）
  useEffect(() => {
    if (!isTauriRuntime()) return;

    let unlisten: (() => void) | null = null;
    listen<{ level: string; message: string }>("game-log", (event) => {
      const { level, message } = event.payload;
      const logLevel: "error" | "info" | "warn" =
        level === "error" || level === "warn" ? level : "info";

      // 使用 log4j 解析器分析日志并更新进度
      if (status === "launching" || status === "preparing") {
        const parsedProgress = log4jParser.parseLog(message);
        if (parsedProgress.stage) {
          const allStages = log4jParser.getAllStages();
          const currentStageIndex = allStages.findIndex(s => s.id === parsedProgress.stage?.id);
          setProgress({
            currentStep: currentStageIndex + 1,
            totalSteps: allStages.length,
            currentStage: parsedProgress.stage.name,
            percentage: parsedProgress.progress,
          });
        }
      }

      setLogs((prev) => {
        const next = [
          ...prev,
          {
            id: ++logIdRef.current,
            timestamp: new Date().toLocaleTimeString(),
            level: logLevel,
            message,
          },
        ];
        return next.length > MAX_LOG_ENTRIES ? next.slice(-MAX_LOG_ENTRIES) : next;
      });
    }).then((fn) => { unlisten = fn; });
    return () => { unlisten?.(); };
  }, [status]);

  // 监听游戏进程退出事件
  useEffect(() => {
    if (!isTauriRuntime()) return;

    let unlisten: (() => void) | null = null;
    listen<number>("game-exited", (event) => {
      const exitCode = event.payload;
      // 退出码不为 0 并不必然表示“无法启动”：如果已收到运行完成事件，
      // 代表游戏至少已打开。关闭时某些模组（如地图模组）可能触发看门狗，
      // 仍会返回非零状态；保留日志供诊断，但不再误报为启动失败。
      const hadFullyStarted = gameFullyStartedRef.current;
      const now = Date.now();
      const timeStr = new Date(now).toLocaleString();
      setLastLaunchTime(timeStr);
      setLaunchEndedAt(now);
      setLastExitCode(exitCode);
      try { localStorage.setItem("rtl-last-launch-time", timeStr); } catch { /* ignore */ }
      setStatus(exitCode === 0 || hadFullyStarted ? "stopped" : "error");
      setProgress(null); // 清理进度状态
      log4jParser.reset(); // 重置日志解析器
      setLogs((prev) => [
        ...prev,
        {
          id: ++logIdRef.current,
          timestamp: new Date(now).toLocaleTimeString(),
          level: exitCode === 0 || hadFullyStarted ? "info" : "warn",
          message: t("launch.provider.gameExitedWithCodeExitCode", { exitCode: exitCode }),
        },
      ]);
    }).then((fn) => { unlisten = fn; });
    return () => { unlisten?.(); };
  }, [t]);

  // 监听游戏完全启动事件（JVM 启动完成、资源加载完成）
  useEffect(() => {
    if (!isTauriRuntime()) return;

    let unlisten: (() => void) | null = null;
    listen<number>("game-fully-started", (event) => {
      const pid = event.payload;
      gameFullyStartedRef.current = true;
      setStatus("running");
      setProgress(null);
      setLogs((prev) => [
        ...prev,
        {
          id: ++logIdRef.current,
          timestamp: new Date().toLocaleTimeString(),
          level: "info",
          message: t("launch.provider.gameFullyStartedPidPidStoppedJvmTracking", { pid: pid }),
        },
      ]);
    }).then((fn) => { unlisten = fn; });
    return () => { unlisten?.(); };
  }, [t]);

  // 监听启动进度事件
  useEffect(() => {
    if (!isTauriRuntime()) return;

    let unlisten: (() => void) | null = null;
    listen<{ current_step: number; total_steps: number; current_stage: string; percentage: number }>("launch-progress", (event) => {
      const { current_step, total_steps, current_stage, percentage } = event.payload;
      setProgress({
        currentStep: current_step,
        totalSteps: total_steps,
        currentStage: current_stage,
        percentage: percentage,
      });
    }).then((fn) => { unlisten = fn; });
    return () => { unlisten?.(); };
  }, []);

  const cancelLaunch = useCallback(
    async () => {
      if (status !== "preparing" && status !== "launching" && status !== "running") {
        return;
      }
      // preflight（解析目录、隔离确认）里进程还没登记，kill_game_process 拦不住；
      // 作废当前这次启动，并把等待中的确认框按取消关掉 (PR #106 CodeRabbit)
      const wasPreflight = status === "preparing" || status === "launching";
      launchSeqRef.current += 1;
      if (isolationPromptRef.current) {
        const resolve = isolationPromptRef.current;
        isolationPromptRef.current = null;
        setIsolationPrompt(null);
        resolve("cancel");
      }
      try {
        const result = await invoke<string>("kill_game_process");
        const now = Date.now();
        setLogs((prev) => [
          ...prev,
          {
            id: ++logIdRef.current,
            timestamp: new Date(now).toLocaleTimeString(),
            level: "warn",
            message: result,
          },
        ]);
        // 立即更新状态为idle
        setStatus("idle");
        setProgress(null);
        setLaunchEndedAt(now);
        setLastExitCode(0);
      } catch (e) {
        const msg = e instanceof Error ? e.message : String(e);
        const failedAt = Date.now();
        setLogs((prev) => [
          ...prev,
          {
            id: ++logIdRef.current,
            timestamp: new Date(failedAt).toLocaleTimeString(),
            level: "warn",
            message: msg,
          },
        ]);
        // preflight 期间进程还没登记，kill 失败是取消的正常路径，不弹错误框；
        // 已经在跑的游戏停不下来时还是要显示错误
        if (!wasPreflight) {
          setErrorMessage(msg);
        }
        // 即使失败也要重置状态
        setStatus("idle");
        setProgress(null);
        setLaunchEndedAt(failedAt);
      }
    },
    [status]
  );

  const launchGame = useCallback(
    async (overrides?: Partial<LaunchConfig>) => {
      const merged = { ...config, ...overrides };

      // 校验必要参数
      if (!merged.minecraftPath) {
        setErrorMessage(t("launch.provider.setTheMinecraftGameDirectory"));
        return;
      }
      if (!merged.javaPath) {
        setErrorMessage(t("launch.provider.setAJavaPath"));
        return;
      }
      if (!merged.versionName) {
        setErrorMessage(t("launch.provider.selectAGameVersion"));
        return;
      }
      if (!selectedProfile) {
        setErrorMessage(t("launch.provider.selectAPlayerAccountFirst"));
        return;
      }

      // 上一次启动还停在隔离确认上：先拒掉，不要动共享状态，
      // 否则会把它的「取消」按钮变回「启动」按钮 (PR #106 CodeRabbit)
      if (isolationPromptRef.current) {
        addLog("warn", t("launch.provider.isolationPromptBusy"));
        return;
      }

      const launchSeq = ++launchSeqRef.current;
      const isStale = () => launchSeqRef.current !== launchSeq;

      setErrorMessage(null);
      setProgress(null);
      log4jParser.reset(); // 重置日志解析器
      const now = Date.now();
      gameFullyStartedRef.current = false;
      setLaunchStartedAt(now);
      setLaunchEndedAt(null);
      setLastExitCode(null);
      setStatus("preparing");
      addLog("info", t("launch.provider.preparingLaunchArguments"));

      try {
        setStatus("launching");
        addLog("info", t("launch.provider.launchVersionVersionName", { versionName: merged.versionName }));
        addLog("info", t("launch.provider.playerName", { name: selectedProfile.name }));
        addLog("info", t("launch.provider.maximumMemoryMaxMemoryMb", { maxMemory: merged.maxMemory }));

        if (merged.loadType !== "0") {
          addLog("info", t("launch.provider.loaderLoadName", { loadName: merged.loadName }));
        }

        // 账户令牌和认证服务器必须与当前选中的账户绑定。此前这里优先使用
        // localStorage 中的全局配置，切换账户后会把旧的第三方 token /
        // Yggdrasil 地址带给新账户，最终在游戏内触发 401。
        const isYggdrasilAccount =
          selectedProfile.authType === "littleskin" ||
          selectedProfile.authType === "third_party";
        const accountAuthToken =
          selectedProfile.authType === "offline"
            ? "0"
            : selectedProfile.accessToken || "";
        const accountYggdrasilApi = isYggdrasilAccount
          ? selectedProfile.yggdrasilUrl || merged.yggdrasilApi || ""
          : "";

        // 首次启动判定为“未知隔离”时先问一次再定 gameDir：
        // 猜错会让玩家看到存档、设置“全没了” (PR #106 cqw-acq important 1)
        const resolution = await invoke<GameDirectoryResolution>(
          "resolve_game_directory_cmd",
          {
            minecraftPath: merged.minecraftPath,
            versionName: merged.versionName || "",
            loadType: merged.loadType || "0",
            loadName: merged.loadName || "",
          }
        );
        // 解析期间被取消：不要再弹确认框
        if (isStale()) {
          addLog("info", t("launch.provider.launchCancelledBeforeStart"));
          return;
        }
        if (resolution.needsConfirm) {
          const choice = await askIsolation(
            resolution.name,
            resolution.confirmReason === "custom" ? "custom" : "content"
          );
          if (isStale()) {
            addLog("info", t("launch.provider.launchCancelledBeforeStart"));
            return;
          }
          if (choice === null) {
            // 开头已经拦过，这里是兜底：不改共享状态
            addLog("warn", t("launch.provider.isolationPromptBusy"));
            return;
          }
          if (choice === "cancel") {
            // 不写标记，也不启动；下次还会再问
            setStatus("idle");
            addLog("info", t("launch.provider.isolationCancelled"));
            return;
          }
          const useIsolation = choice === "isolated";
          await invoke("set_instance_isolation_cmd", {
            minecraftPath: merged.minecraftPath,
            name: resolution.name,
            isolated: useIsolation,
          });
          if (isStale()) {
            addLog("info", t("launch.provider.launchCancelledBeforeStart"));
            return;
          }
          // 通知已挂载的页面重新解析目录，否则截图／世界页会继续读旧目录
          notifyIsolationChanged();
          addLog(
            "info",
            t(
              useIsolation
                ? "launch.provider.isolationSetIsolated"
                : "launch.provider.isolationSetShared",
              { instance: resolution.name }
            )
          );
        }

        // preflight 里用户可能已经取消；此时进程还没登记，取消标记要自己看
        // (PR #106 CodeRabbit)
        if (isStale()) {
          addLog("info", t("launch.provider.launchCancelledBeforeStart"));
          return;
        }

        const result = await invoke<string>("launch_game", {
          minecraftPath: merged.minecraftPath,
          javaPath: merged.javaPath,
          wrapperPath: merged.wrapperPath,
          maxMemory: merged.maxMemory,
          versionName: merged.versionName,
          minecraftVersion: merged.minecraftVersion,
          playerName: merged.playerName || selectedProfile.name,
          authToken: accountAuthToken,
          uuid: merged.uuid || selectedProfile.uuid || selectedProfile.id,
          authlibInjectorPath: merged.authlibInjectorPath,
          yggdrasilApi: accountYggdrasilApi,
          prefetchedData: accountYggdrasilApi ? merged.prefetchedData : "",
          loadType: merged.loadType,
          loadName: merged.loadName,
          windowWidth: merged.windowWidth || "873",
          windowHeight: merged.windowHeight || "486",
          customJvmArgs: merged.customJvmArgs || "",
        });

        setLastCommandArgs(result);
        setStatus("running");
        addLog("info", t("launch.provider.gameLaunched"));
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        if (isLaunchCancelledError(msg)) {
          // 用户在准备阶段取消：cancelLaunch 已把状态设为 idle 并记录了取消日志，
          // 这里不再覆盖为启动失败。
          return;
        }
        const endedAt = Date.now();
        setLaunchEndedAt(endedAt);
        setStatus("error");
        setErrorMessage(msg);
        addLog("error", `${t("launch.provider.launchFailed")}: ${msg}`);
      }
    },
    [config, selectedProfile, addLog, t, askIsolation]
  );

  const generateReport = useCallback<() => LaunchAnalysisReport>(
    () => {
      const finalStatus: LaunchAnalysisReport["finalStatus"] =
        status === "running"
          ? "running"
          : status === "stopped"
            ? "stopped"
            : status === "error"
              ? "error"
              : status === "launching" || status === "preparing"
                ? "in_progress"
                : "idle";
      const report = analyzeLaunchLogs(logs, {
        language,
        startedAt: launchStartedAt,
        endedAt: launchEndedAt,
        exitCode: lastExitCode,
        finalStatus,
        accountType: selectedProfile?.authType,
      });
      return {
        ...report,
        launchParameters: lastCommandArgs ?? undefined,
      };
    },
    [logs, language, launchStartedAt, launchEndedAt, lastExitCode, status, selectedProfile, lastCommandArgs],
  );

  const exportLaunchReport = useCallback(async () => {
    try {
      const report = generateReport();
      const reportJson = JSON.stringify(report, null, 2);
      const consoleLogs = logs
        .map((l) => `[${l.timestamp}] [${l.level.toUpperCase()}] ${l.message}`)
        .join("\n");
      return await invoke<string>("export_launch_report", {
        minecraftPath: config.minecraftPath,
        versionName: config.versionName,
        loadType: config.loadType || "0",
        loadName: config.loadName || "",
        launchParameters: lastCommandArgs ?? "",
        accountType: selectedProfile?.authType ?? "offline",
        reportJson,
        consoleLogs,
      });
    } catch (err) {
      console.error("导出启动报告失败:", err);
      throw err;
    }
  }, [config, lastCommandArgs, selectedProfile, generateReport, logs]);

  return (
    <LaunchContext.Provider
      value={{
        config,
        updateConfig,
        status,
        logs,
        errorMessage,
        launchGame,
        cancelLaunch,
        clearLogs,
        lastCommandArgs,
        lastLaunchTime,
        configLoaded,
        progress,
        launchStartedAt,
        launchEndedAt,
        lastExitCode,
        generateReport,
        exportLaunchReport,
      }}
    >
      {children}
      <IsolationConfirmDialog
        open={isolationPrompt !== null}
        instanceName={isolationPrompt?.name ?? ""}
        reason={isolationPrompt?.reason ?? "content"}
        onChoose={handleIsolationChoice}
      />
    </LaunchContext.Provider>
  );
}
