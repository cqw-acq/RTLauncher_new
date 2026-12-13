"use client";

import { AnimatePresence, motion } from "framer-motion";
import { Download, Loader2, AlertCircle, RefreshCw, Coffee, Search } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { fadeIn } from "@/lib/motion";
import type { TranslationKey } from "@/components/i18n/use-i18n";
import type { JavaRuntimeDownloads } from "./use-java-runtime-downloads";

type JavaDownloadTabProps = JavaRuntimeDownloads & {
  t: (key: TranslationKey, values?: Record<string, string | number>) => string;
};

/**
 * Java 下载 tab 的展示部分，只接 props。
 * 状态由 DownloadPage 顶层调用的 useJavaRuntimeDownloads 持有。
 */
export function JavaDownloadTab({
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
  t,
}: JavaDownloadTabProps) {
  return (
    <div className="flex-1 min-h-0 flex flex-col gap-4 mt-4">
      <div className="shrink-0">
        <div className="flex items-center justify-between gap-4">
          <div className="flex items-center gap-1">
            <Button
              variant={javaVersionFilter === "all" ? "default" : "ghost"}
              size="sm"
              onClick={() => setJavaVersionFilter("all")}
              className="text-xs"
            >
              {t("download.all")}
            </Button>
            <Button
              variant={javaVersionFilter === "jre" ? "default" : "ghost"}
              size="sm"
              onClick={() => setJavaVersionFilter("jre")}
              className="text-xs"
            >
              JRE
            </Button>
            <Button
              variant={javaVersionFilter === "jdk" ? "default" : "ghost"}
              size="sm"
              onClick={() => setJavaVersionFilter("jdk")}
              className="text-xs"
            >
              JDK
            </Button>
          </div>
          <div className="relative w-64">
            <Search className="absolute left-3 top-1/2 -translate-y-1/2 size-4 text-muted-foreground" />
            <Input
              placeholder={t("download.searchJavaPlaceholder")}
              value={javaSearchQuery}
              onChange={(e) => setJavaSearchQuery(e.target.value)}
              className="pl-9 h-8 text-sm"
            />
          </div>
        </div>
      </div>

      <AnimatePresence mode="wait">
        {javaVersionsLoading ? (
          <motion.div
            key="loading"
            className="flex flex-1 flex-col items-center justify-center gap-3 text-muted-foreground"
            variants={fadeIn}
            initial="initial"
            animate="animate"
            exit="exit"
          >
            <Loader2 className="size-8 animate-spin" />
            <p className="text-sm">{t("download.loadingVersionList")}</p>
          </motion.div>
        ) : javaMessage && javaMessage.type === "error" ? (
          <motion.div
            key="error"
            className="flex flex-1 flex-col items-center justify-center gap-3 text-muted-foreground"
            variants={fadeIn}
            initial="initial"
            animate="animate"
            exit="exit"
          >
            <AlertCircle className="size-8 text-destructive" />
            <p className="text-sm">{t("download.failedToGetVersionList")}</p>
            <p className="text-xs">{javaMessage.text}</p>
            <Button variant="outline" size="sm" onClick={loadJavaVersions} className="mt-2 gap-2">
              <RefreshCw className="size-3.5" />
              {t("download.retry")}
            </Button>
          </motion.div>
        ) : filteredJavaVersions.length === 0 ? (
          <motion.div
            key="empty"
            className="flex flex-1 flex-col items-center justify-center gap-3 text-muted-foreground py-16"
            variants={fadeIn}
            initial="initial"
            animate="animate"
            exit="exit"
          >
            <Coffee className="size-10 opacity-40" />
            <p className="text-sm">{t("download.noMatchingJavaVersions")}</p>
          </motion.div>
        ) : (
          <motion.div
            key="list"
            className="flex-1 min-h-0 overflow-y-auto rounded-xl border border-border bg-card"
            variants={fadeIn}
            initial="initial"
            animate="animate"
            exit="exit"
          >
            {filteredJavaVersions.map((v, index) => {
              const isDownloading = tasks.some(t =>
                t.label === v.name && t.status === "downloading"
              );
              const task = tasks.find(t => t.label === v.name);
              return (
                <button
                  key={v.name}
                  type="button"
                  onClick={() => handleJavaDownload(v.name)}
                  className="group flex w-full items-center justify-between px-4 py-3 hover:bg-accent/50 transition-colors duration-200 border-b border-border last:border-b-0 text-left"
                  disabled={isDownloading}
                >
                  <div className="flex items-center gap-4 min-w-0">
                    <div className="flex flex-col gap-0.5">
                      <span className="font-semibold text-sm leading-none">
                        {v.name}
                      </span>
                      <span className="text-xs text-muted-foreground">
                        {v.version}
                      </span>
                    </div>
                  </div>

                  {task && task.status === "downloading" && task.progress !== undefined && (
                    <div className="flex items-center gap-2">
                      <span className="text-xs text-muted-foreground">
                        {task.progress.toFixed(1)}%
                      </span>
                    </div>
                  )}

                  <div className="flex items-center gap-2">
                    {task && task.status === "downloading" ? (
                      <Loader2 className="size-4 text-primary animate-spin" />
                    ) : (
                      <Download className="size-4 text-muted-foreground opacity-0 group-hover:opacity-100 transition-opacity duration-200" />
                    )}
                  </div>
                </button>
              );
            })}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
