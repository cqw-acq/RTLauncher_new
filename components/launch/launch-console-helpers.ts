export type ConsoleTab = "logs" | "analysis";

export const LOG_LEVELS = ["fatal", "error", "warn", "info", "debug"] as const;
export type LogLevel = (typeof LOG_LEVELS)[number];

export const levelColors: Record<string, string> = {
  fatal: "text-red-600 dark:text-red-400",
  error: "text-destructive",
  warn: "text-amber-500",
  info: "text-muted-foreground",
  debug: "text-sky-500",
};

export const levelBgColors: Record<string, string> = {
  fatal: "bg-red-500/10 border-red-500/30",
  error: "bg-destructive/10 border-destructive/30",
  warn: "bg-amber-500/10 border-amber-500/30",
  info: "bg-muted/50 border-border/30",
  debug: "bg-sky-500/10 border-sky-500/30",
};

export const levelDotColors: Record<string, string> = {
  fatal: "bg-red-500",
  error: "bg-destructive",
  warn: "bg-amber-500",
  info: "bg-muted-foreground/60",
  debug: "bg-sky-500",
};

export function autoGuessLevel(message: string): LogLevel {
  const lower = message.toLowerCase();
  if (lower.includes("fatal") || lower.includes("overwriting existing")) return "fatal";
  if (lower.includes("error") || lower.includes("exception") || lower.includes("stacktrace")) return "error";
  if (lower.includes("warn") || lower.includes("warning")) return "warn";
  if (lower.includes("debug") || lower.includes("trace")) return "debug";
  return "info";
}

export interface LogLine {
  id: number;
  timestamp: string;
  level: LogLevel;
  message: string;
}

export function countLevels(logs: LogLine[]) {
  const counts: Record<LogLevel, number> = { fatal: 0, error: 0, warn: 0, info: 0, debug: 0 };
  for (const log of logs) {
    counts[log.level]++;
  }
  return counts;
}
