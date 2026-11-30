import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ModDependencyPanel } from "./mod-dependency-panel";

const state = vi.hoisted(() => ({
  instance: {} as Record<string, unknown>,
  launch: { config: {}, logs: [] },
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/hooks/use-instance-path", () => ({ useInstancePath: () => state.instance }));
vi.mock("@/components/launch/launch-provider", () => ({ useLaunchContext: () => state.launch }));
vi.mock("@/components/i18n/use-i18n", () => ({ useI18n: () => ({ t: (key: string) => key }) }));

const invokeMock = vi.mocked(invoke);

const selectedInstance = { name: "a", minecraft_version: "1.21.1", loader: "Fabric", mods_count: 1 };

function callsFor(command: string) {
  return invokeMock.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
}

function buttons() {
  return screen.getAllByRole("button") as HTMLButtonElement[];
}

describe("ModDependencyPanel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    state.instance = { instanceDir: "/a/versions/a", selectedInstance, loading: false };
    invokeMock.mockImplementation(async (command) => {
      switch (command) {
        case "get_mod_dependencies_analysis":
          return {
            total_mods: 1,
            missing_dependencies: [
              { mod_id: "sodium", mod_name: "sodium", issue_type: "missing", required_by: ["sodium-extra"] },
            ],
            version_mismatches: [],
            incompatible_mods: [],
            all_resolved: false,
          };
        case "analyze_loader_logs":
          return { has_crash: false, errors: [], summary: "" };
        case "auto_download_with_dependencies":
          return [{ mod_id: "sodium", source: "modrinth", success: true, message: "ok" }];
        case "check_mod_installed":
          return true;
        default:
          return undefined;
      }
    });
  });

  afterEach(() => {
    cleanup();
  });

  it("blocks analysis and repairs while the instance scan is running", async () => {
    const { rerender } = render(<ModDependencyPanel />);
    await screen.findByText("sodium");
    expect(buttons().every((button) => !button.disabled)).toBe(true);

    // The game directory changes: the new path is known, its instances are not.
    state.instance = { instanceDir: "/b/versions/a", selectedInstance: null, loading: true };
    invokeMock.mockClear();
    rerender(<ModDependencyPanel />);

    expect(buttons().length).toBeGreaterThanOrEqual(5);
    for (const button of buttons()) {
      expect(button.disabled).toBe(true);
      fireEvent.click(button);
    }
    expect(invokeMock.mock.calls.filter(([name]) => name !== "analyze_loader_logs")).toEqual([]);

    // Once scanned, everything refers to the new directory and its instance.
    state.instance = { instanceDir: "/b/versions/a", selectedInstance, loading: false };
    rerender(<ModDependencyPanel />);
    await waitFor(() => expect(callsFor("get_mod_dependencies_analysis")).toEqual([{ instanceDir: "/b/versions/a" }]));
    await waitFor(() => expect(buttons().every((button) => !button.disabled)).toBe(true));
  });

  it("lets the backend complete the dependencies of a mod that is already installed", async () => {
    render(<ModDependencyPanel />);
    await screen.findByText("sodium");

    fireEvent.click(screen.getByText("launch.modDeps.batchFix"));
    await waitFor(() =>
      expect(callsFor("auto_download_with_dependencies")).toEqual([
        { instanceDir: "/a/versions/a", modId: "sodium", mcVersion: "1.21.1", loader: "fabric" },
      ]),
    );
    expect(callsFor("check_mod_installed")).toEqual([]);
  });
});
