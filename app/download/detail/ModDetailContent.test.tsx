import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import ModDetailContent from "./ModDetailContent";

const startResourceDownload = vi.hoisted(() => vi.fn());
const settings = vi.hoisted(() => ({
  general: { autoDownloadModDependencies: true, language: "en-US" },
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("next/navigation", () => ({ useRouter: () => ({ push: vi.fn() }) }));
vi.mock("@/components/download/download-provider", () => ({
  useDownloadManager: () => ({ startModDownload: vi.fn(), startResourceDownload, tasks: [] }),
}));
vi.mock("@/components/settings/settings-provider", () => ({ useSettings: () => ({ settings }) }));
vi.mock("@/hooks/use-instance-path", () => ({
  useInstancePath: () => ({ instanceDir: undefined, selectedInstance: null }),
}));
vi.mock("@/hooks/use-mod-favorites", () => ({
  useModFavorites: () => ({ favorites: [], toggleFavorite: vi.fn() }),
}));

const invokeMock = vi.mocked(invoke);
const FILE_URL = "https://cdn.modrinth.com/data/AAA/versions/BBB/sodium-fabric-0.6.0.jar";

/** Shows the page of a Fabric mod and answers the dependency lookup with `dependencies`. */
function mockBackend(dependencies: () => Promise<unknown>) {
  invokeMock.mockImplementation(async (command) => {
    switch (command) {
      case "get_modrinth_project":
        return JSON.stringify({ title: "Sodium", project_type: "mod", loaders: ["fabric"], categories: [] });
      case "search_moddata":
        return "[]";
      case "get_modrinth_mod_files":
        return JSON.stringify({ "1.21.1": [[["Fabric", "release"], FILE_URL]] });
      case "get_modrinth_required_dependencies":
        return dependencies();
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
}

async function downloadTheFile() {
  render(<ModDetailContent modId="sodium" />);
  fireEvent.click(await screen.findByText("Download"));
  await waitFor(() => expect(startResourceDownload).toHaveBeenCalled());
}

function dependency(name: string) {
  return { projectId: name.toUpperCase(), projectSlug: name, projectName: name, downloadUrl: `https://cdn.modrinth.com/${name}.jar` };
}

describe("ModDetailContent dependency notice", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    startResourceDownload.mockReset();
    startResourceDownload.mockImplementation(async (_kind: string, slug: string) => {
      if (slug === "broken") throw new Error("could not start");
      return 7;
    });
    vi.stubGlobal("fetch", vi.fn(async () => ({ ok: false })));
    vi.spyOn(console, "warn").mockImplementation(() => {});
    vi.spyOn(console, "error").mockImplementation(() => {});
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("downloads what was resolved and lists what was not", async () => {
    mockBackend(async () => ({
      dependencies: [dependency("cloth-config"), dependency("broken")],
      unresolved: [
        { platform: "modrinth", projectId: "P7dR8mSH", name: "Fabric API", reason: "noCompatibleFile" },
        { platform: "modrinth", projectId: "X", name: "Lithium", reason: "lookupFailed", detail: "503" },
      ],
    }));
    await downloadTheFile();

    const alert = await screen.findByRole("alert");
    expect(alert.dataset.variant).toBe("destructive");
    expect(alert.textContent).toContain("Not all dependencies of Sodium");
    expect(alert.textContent).toContain("Lookup failed, not downloaded: Lithium");
    expect(alert.textContent).toContain("Could not start the download: broken");
    expect(alert.textContent).toContain("possibly not needed: Fabric API");
    const started = startResourceDownload.mock.calls.map((call) => call[5]);
    expect(started).toEqual([FILE_URL, "https://cdn.modrinth.com/cloth-config.jar", "https://cdn.modrinth.com/broken.jar"]);
  });

  it("only hints at dependencies without a compatible file", async () => {
    mockBackend(async () => ({
      dependencies: [dependency("cloth-config")],
      unresolved: [{ platform: "modrinth", projectId: "P7dR8mSH", name: "Fabric API", reason: "noCompatibleFile" }],
    }));
    await downloadTheFile();
    const alert = await screen.findByRole("alert");
    expect(alert.dataset.variant).toBe("default");
    expect(alert.textContent).toContain("Some dependencies of Sodium");
  });

  it("tells the user when the lookup fails as a whole", async () => {
    mockBackend(() => Promise.reject("Modrinth API returned 503"));
    await downloadTheFile();
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Dependency lookup failed, no dependencies were downloaded: Modrinth API returned 503");
    // The selected file is downloaded all the same.
    expect(startResourceDownload.mock.calls.map((call) => call[5])).toEqual([FILE_URL]);
  });

  it("stays quiet when every dependency was handled", async () => {
    mockBackend(async () => ({ dependencies: [dependency("cloth-config")], unresolved: [] }));
    await downloadTheFile();
    await waitFor(() => expect(startResourceDownload).toHaveBeenCalledTimes(2));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
