import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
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

function analysisOf(missing: string) {
  return {
    total_mods: 1,
    missing_dependencies: [{ mod_id: missing, mod_name: missing, issue_type: "missing", required_by: ["x"] }],
    version_mismatches: [],
    incompatible_mods: [],
    all_resolved: false,
  };
}

function reportOf(missing: string) {
  return {
    has_crash: true,
    errors: [{ error_type: "missing", mod_id: missing, message: `log line of ${missing}` }],
    summary: "",
  };
}

function buttons() {
  return screen.getAllByRole("button") as HTMLButtonElement[];
}

describe("ModDependencyPanel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    state.instance = { instanceDir: "/a/versions/a", resolved: true, selectedInstance, loading: false };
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

    // A rescan of the same directory keeps what is known about it.
    state.instance = { instanceDir: "/a/versions/a", resolved: true, selectedInstance: null, loading: true };
    invokeMock.mockClear();
    rerender(<ModDependencyPanel />);
    screen.getByText("sodium");
    expect(buttons().length).toBeGreaterThanOrEqual(5);
    for (const button of buttons()) {
      expect(button.disabled).toBe(true);
      fireEvent.click(button);
    }

    // The game directory changes: the new path is known, its instances are not.
    state.instance = { instanceDir: "/b/versions/a", resolved: true, selectedInstance: null, loading: true };
    rerender(<ModDependencyPanel />);
    expect(screen.queryByText("sodium")).toBeNull();
    screen.getByText("launch.modDeps.analyzing");
    for (const button of buttons()) {
      expect(button.disabled).toBe(true);
      fireEvent.click(button);
    }
    expect(invokeMock.mock.calls.filter(([name]) => name !== "analyze_loader_logs")).toEqual([]);

    // Once scanned, everything refers to the new directory and its instance.
    state.instance = { instanceDir: "/b/versions/a", resolved: true, selectedInstance, loading: false };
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

  it("marks a repair from the log as failed when any of its results failed", async () => {
    invokeMock.mockImplementation(async (command) => {
      switch (command) {
        case "get_mod_dependencies_analysis":
          return analysisOf("other");
        case "analyze_loader_logs":
          return reportOf("sodium");
        case "auto_download_with_dependencies":
          return [
            { mod_id: "sodium", source: "modrinth", success: true, message: "installed" },
            { mod_id: "sodium", source: "limit", success: false, message: "not checked" },
          ];
        default:
          return undefined;
      }
    });
    render(<ModDependencyPanel />);
    fireEvent.click(await screen.findByTitle(/./));
    expect((await screen.findByText("installed；not checked")).className).toContain("text-destructive");
  });

  describe("after a switch to another directory", () => {
    const inB = { instanceDir: "/b/versions/b", resolved: true, selectedInstance, loading: false };

    /** Answers for /a are held back until `answer` is called; /b has its own. */
    function holdBackA() {
      const pending: Record<string, (value: unknown) => void> = {};
      invokeMock.mockImplementation((command, args) => {
        const dir = (args as { instanceDir: string }).instanceDir;
        if (dir.startsWith("/a/")) {
          return new Promise((resolve) => {
            pending[command] = resolve;
          });
        }
        switch (command) {
          case "get_mod_dependencies_analysis":
          case "deep_analyze_with_api":
            return Promise.resolve(analysisOf("b-missing"));
          case "analyze_loader_logs":
            return Promise.resolve(reportOf("b-log"));
          default:
            return Promise.resolve([]);
        }
      });
      return async (command: string, value: unknown) => {
        await act(async () => {
          pending[command](value);
        });
      };
    }

    it("drops late analyses and loader reports of the old directory", async () => {
      const answer = holdBackA();
      const { rerender } = render(<ModDependencyPanel />);
      fireEvent.click(screen.getByText("launch.modDeps.deepAnalysis"));
      state.instance = inB;
      rerender(<ModDependencyPanel />);
      await screen.findByText("b-missing");
      await screen.findByText("b-log");

      await answer("get_mod_dependencies_analysis", analysisOf("a-missing"));
      await answer("deep_analyze_with_api", analysisOf("a-deep"));
      await answer("analyze_loader_logs", reportOf("a-log"));
      expect(screen.queryByText("a-missing")).toBeNull();
      expect(screen.queryByText("a-deep")).toBeNull();
      expect(screen.queryByText("a-log")).toBeNull();
      expect(screen.queryByText("launch.modDeps.apiMode")).toBeNull();
      screen.getByText("b-missing");
      screen.getByText("b-log");
      // The deep analysis of /a does not block the buttons of /b either.
      expect(buttons().every((button) => !button.disabled)).toBe(true);
    });

    it("drops late download results and progress of the old directory", async () => {
      const answer = holdBackA();
      const { rerender } = render(<ModDependencyPanel />);
      await answer("get_mod_dependencies_analysis", analysisOf("b-missing"));
      await answer("analyze_loader_logs", reportOf("b-log"));
      fireEvent.click(await screen.findByText("launch.modDeps.batchFix"));
      fireEvent.click(screen.getByTitle(/./));
      expect(callsFor("auto_download_with_dependencies").length).toBe(2);

      state.instance = inB;
      rerender(<ModDependencyPanel />);
      await screen.findByText("b-missing");
      await screen.findByText("b-log");
      expect(buttons().every((button) => !button.disabled)).toBe(true);

      await answer("auto_download_with_dependencies", [
        { mod_id: "b-missing", source: "modrinth", success: true, message: "installed in a" },
        { mod_id: "b-log", source: "modrinth", success: true, message: "installed in a" },
      ]);
      expect(screen.queryByText(/installed in a/)).toBeNull();
      expect(buttons().every((button) => !button.disabled)).toBe(true);
    });
  });
});
