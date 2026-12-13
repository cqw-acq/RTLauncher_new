import type { TranslationKey } from "@/components/i18n/use-i18n";

/**
 * launch_game 返回的错误码前缀，须与 src-tauri/src/handler/launcher/java_runtime.rs
 * 中的 ROSETTA_REQUIRED_ERROR / X86_64_JAVA_UNAVAILABLE_ERROR 保持一致。
 */
export const ROSETTA_REQUIRED_ERROR = "ROSETTA_REQUIRED";
export const X86_64_JAVA_UNAVAILABLE_ERROR = "X86_64_JAVA_UNAVAILABLE";

type Translate = (
  key: TranslationKey,
  values?: Record<string, string | number>,
) => string;

function detailAfter(message: string, code: string): string {
  return message.slice(code.length).replace(/^:\s*/, "");
}

/** 把带错误码的启动错误换成本地化文案，其它错误原样返回。 */
export function localizeLaunchError(message: string, t: Translate): string {
  const trimmed = message.trim();
  if (trimmed.startsWith(ROSETTA_REQUIRED_ERROR)) {
    return t("launch.provider.rosettaRequired");
  }
  if (trimmed.startsWith(X86_64_JAVA_UNAVAILABLE_ERROR)) {
    return t("launch.provider.x86JavaUnavailable", {
      error: detailAfter(trimmed, X86_64_JAVA_UNAVAILABLE_ERROR),
    });
  }
  return message;
}
