import { describe, expect, it } from "vitest";
import enUS from "@/components/i18n/locales/en-US.json";
import { localizeLaunchError } from "./launch-errors";

function t(key: string, values?: Record<string, string | number>): string {
  const text = key
    .split(".")
    .reduce<unknown>(
      (node, part) => (node as Record<string, unknown> | undefined)?.[part],
      enUS,
    );
  if (typeof text !== "string") return key;
  return text.replace(/\{(\w+)\}/g, (_, name) => String(values?.[name] ?? ""));
}

describe("localizeLaunchError", () => {
  it("explains that Rosetta 2 is required", () => {
    const message = localizeLaunchError(
      "ROSETTA_REQUIRED: 该版本只有 x86_64 原生库，需要 Rosetta 2 才能在 Apple Silicon 上运行",
      t,
    );
    expect(message).toBe(enUS.launch.provider.rosettaRequired);
    expect(message).toContain("softwareupdate --install-rosetta");
  });

  it("keeps the backend detail when the x86_64 Java cannot be prepared", () => {
    expect(
      localizeLaunchError("X86_64_JAVA_UNAVAILABLE: HTTP 503", t),
    ).toBe(
      enUS.launch.provider.x86JavaUnavailable.replace("{error}", "HTTP 503"),
    );
  });

  it("leaves other launch errors untouched", () => {
    expect(localizeLaunchError("启动游戏失败: boom", t)).toBe(
      "启动游戏失败: boom",
    );
  });
});
