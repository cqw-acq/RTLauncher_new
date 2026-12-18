import "@testing-library/jest-dom/vitest";

import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import ScreenshotsPage from "./page";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

vi.mock("@/components/launch/launch-provider", () => ({
  useLaunchContext: () => ({
    config: { minecraftPath: "/mc" },
    configLoaded: true,
  }),
}));

const pathState = vi.hoisted(() => ({ instanceDir: "/mc/versions/a" as string | undefined }));

vi.mock("@/hooks/use-instance-path", () => ({
  useInstancePath: () => ({
    instanceDir: pathState.instanceDir,
    resolved: true,
    resolveError: null,
  }),
}));

const invokeMock = vi.mocked(invoke);

function shot(name: string, dir: string) {
  return { name, path: `${dir}/screenshots/${name}`, size: 1, is_dir: false };
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("GameSettingsScreenshots", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    pathState.instanceDir = "/mc/versions/a";
    invokeMock.mockResolvedValue([] as never);
  });

  it("discards a listing that finishes after the directory changed", async () => {
    let resolveFirst: (files: unknown) => void = () => {};
    invokeMock
      .mockImplementationOnce(
        () => new Promise((resolve) => { resolveFirst = resolve; }) as never
      )
      .mockImplementationOnce(
        () => Promise.resolve([shot("b.png", "/mc/versions/b")]) as never
      );

    const { rerender } = render(<ScreenshotsPage />);

    // 切到另一个实例目录
    pathState.instanceDir = "/mc/versions/b";
    rerender(<ScreenshotsPage />);

    await waitFor(() => {
      expect(screen.getByText("b.png")).toBeInTheDocument();
    });

    // 旧目录的列表现在才返回，不能覆盖新结果
    resolveFirst([shot("a.png", "/mc/versions/a")]);

    await waitFor(() => {
      expect(screen.queryByText("a.png")).not.toBeInTheDocument();
    });
    expect(screen.getByText("b.png")).toBeInTheDocument();
  });

  it("shows loading instead of the previous directory's cards while resolving", async () => {
    invokeMock.mockImplementation(
      () => Promise.resolve([shot("a.png", "/mc/versions/a")]) as never
    );

    const { rerender } = render(<ScreenshotsPage />);
    await waitFor(() => {
      expect(screen.getByText("a.png")).toBeInTheDocument();
    });

    // 目录被换掉（解析还没回来）：旧卡片要清掉
    pathState.instanceDir = undefined;
    rerender(<ScreenshotsPage />);

    await waitFor(() => {
      expect(screen.queryByText("a.png")).not.toBeInTheDocument();
    });
  });
});
