import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useInstances } from "./use-instances";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

const invokeMock = vi.mocked(invoke);

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("useInstances", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("reuses an in-flight scan when navigation remounts the hook", async () => {
    let resolveInstances: (value: { name: string; minecraft_version: string; loader: string; mods_count: number }[]) => void;
    const pendingInstances = new Promise<{ name: string; minecraft_version: string; loader: string; mods_count: number }[]>((resolve) => {
      resolveInstances = resolve;
    });
    invokeMock.mockReturnValueOnce(pendingInstances as never);

    const firstMount = renderHook(() => useInstances("/minecraft/versions/navigation-test"));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledTimes(1);
    });

    firstMount.unmount();
    const secondMount = renderHook(() => useInstances("/minecraft/versions/navigation-test"));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledTimes(1);
    });

    resolveInstances!([
      {
        name: "example",
        minecraft_version: "1.21.1",
        loader: "Vanilla",
        mods_count: 0,
      },
    ]);

    await waitFor(() => {
      expect(secondMount.result.current.instances).toHaveLength(1);
      expect(secondMount.result.current.loading).toBe(false);
    });
  });

  function instance(name: string) {
    return { name, minecraft_version: "1.21.1", loader: "Fabric", mods_count: 0 };
  }

  function deferred() {
    let resolve!: (value: ReturnType<typeof instance>[]) => void;
    let reject!: (reason: unknown) => void;
    const promise = new Promise<ReturnType<typeof instance>[]>((res, rej) => {
      resolve = res;
      reject = rej;
    });
    return { promise, resolve, reject };
  }

  /** Records what every single render returned, including the first one after a change. */
  function renderPath(initialPath: string | undefined) {
    const renders: { path: string | undefined; names: string[]; loading: boolean }[] = [];
    const hook = renderHook(
      ({ path }: { path: string | undefined }) => {
        const result = useInstances(path);
        renders.push({ path, names: result.instances.map((i) => i.name), loading: result.loading });
        return result;
      },
      { initialProps: { path: initialPath } },
    );
    return { ...hook, renders };
  }

  it("never returns the previous directory's instances after the path changes", async () => {
    const second = deferred();
    invokeMock.mockResolvedValueOnce([instance("old")] as never).mockReturnValueOnce(second.promise as never);

    const { result, rerender, renders } = renderPath("/switch/a");
    // The very first render is already "loading": nothing was scanned yet.
    expect(renders[0]).toEqual({ path: "/switch/a", names: [], loading: true });
    await waitFor(() => expect(result.current.instances.map((i) => i.name)).toEqual(["old"]));

    rerender({ path: "/switch/b" });
    const afterSwitch = renders.filter((r) => r.path === "/switch/b");
    expect(afterSwitch.length).toBeGreaterThan(0);
    expect(afterSwitch.every((r) => r.names.length === 0 && r.loading)).toBe(true);

    second.resolve([instance("new")]);
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.instances.map((i) => i.name)).toEqual(["new"]);
  });

  it("drops the previous directory's instances when the new scan fails", async () => {
    invokeMock
      .mockResolvedValueOnce([instance("old")] as never)
      .mockRejectedValueOnce(new Error("scan failed"));

    const { result, rerender } = renderPath("/fail/a");
    await waitFor(() => expect(result.current.instances).toHaveLength(1));

    rerender({ path: "/fail/b" });
    await waitFor(() => expect(result.current.loading).toBe(false));
    expect(result.current.instances).toEqual([]);
    expect(result.current.error).toContain("scan failed");
  });

  it("ignores a scan of the previous directory that finishes late", async () => {
    const slow = deferred();
    invokeMock.mockReturnValueOnce(slow.promise as never).mockResolvedValueOnce([instance("new")] as never);

    const { result, rerender } = renderPath("/late/a");
    rerender({ path: "/late/b" });
    await waitFor(() => expect(result.current.instances.map((i) => i.name)).toEqual(["new"]));

    await act(async () => slow.resolve([instance("old")]));
    expect(result.current.instances.map((i) => i.name)).toEqual(["new"]);
    expect(result.current.loading).toBe(false);
  });

  it("keeps the list while the same directory is refetched", async () => {
    const again = deferred();
    invokeMock.mockResolvedValueOnce([instance("kept")] as never).mockReturnValueOnce(again.promise as never);

    const { result } = renderPath("/refetch/a");
    await waitFor(() => expect(result.current.instances).toHaveLength(1));

    act(() => result.current.refetch());
    expect(result.current.loading).toBe(true);
    expect(result.current.instances.map((i) => i.name)).toEqual(["kept"]);

    await act(async () => again.resolve([instance("kept"), instance("added")]));
    expect(result.current.loading).toBe(false);
    expect(result.current.instances.map((i) => i.name)).toEqual(["kept", "added"]);
  });

  it("is idle without a directory", () => {
    const { result } = renderPath(undefined);
    expect(result.current).toMatchObject({ instances: [], loading: false, error: null });
    expect(invokeMock).not.toHaveBeenCalled();
  });
});
