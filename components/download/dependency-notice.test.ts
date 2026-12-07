import { describe, expect, it, vi } from "vitest";

import {
  buildDependencyNotice,
  downloadRequiredDependencies,
  type ModDependencyResolution,
  type ResolvedModDependency,
  type UnresolvedDependencyReason,
  type UnresolvedModDependency,
} from "./dependency-notice";

function unresolved(name: string, reason: UnresolvedDependencyReason, detail?: string): UnresolvedModDependency {
  return { platform: "modrinth", projectId: name.toUpperCase(), name, reason, detail };
}

function dependency(name: string): ResolvedModDependency {
  return { projectId: name.toUpperCase(), projectSlug: name, projectName: name, downloadUrl: `https://cdn.modrinth.com/${name}.jar` };
}

describe("buildDependencyNotice", () => {
  it("says nothing when every dependency is taken care of", () => {
    expect(buildDependencyNotice([], [])).toBeNull();
  });

  it("only hints at dependencies without a compatible file", () => {
    expect(buildDependencyNotice([unresolved("Fabric API", "noCompatibleFile")])).toEqual({
      hintOnly: true,
      lines: [{ key: "download.dependencyNotice.noCompatibleFile", values: { names: "Fabric API" } }],
    });
  });

  it("lists every kind of problem, failures before hints", () => {
    const notice = buildDependencyNotice(
      [
        unresolved("Fabric API", "noCompatibleFile"),
        unresolved("Cloth Config", "lookupFailed"),
        unresolved("Lib", "limitReached"),
        unresolved("Sodium", "fileNameConflict", "sodium.jar"),
        unresolved("Lithium", "lookupFailed"),
      ],
      [dependency("iris")],
    );
    expect(notice).toEqual({
      hintOnly: false,
      lines: [
        { key: "download.dependencyNotice.lookupFailed", values: { names: "Cloth Config, Lithium" } },
        { key: "download.dependencyNotice.limitReached", values: { names: "Lib" } },
        { key: "download.dependencyNotice.fileNameConflict", values: { names: "Sodium (sodium.jar)" } },
        { key: "download.dependencyNotice.startFailed", values: { names: "iris" } },
        { key: "download.dependencyNotice.noCompatibleFile", values: { names: "Fabric API" } },
      ],
    });
  });

  it("keeps long lists short", () => {
    const many = Array.from({ length: 8 }, (_, index) => unresolved(`m${index}`, "limitReached"));
    expect(buildDependencyNotice(many)?.lines[0].values.names).toBe("m0, m1, m2, m3, m4 +3");
  });

  it("tells when the selected file itself was not found", () => {
    const notFound = { ...unresolved("sodium", "selectedFileNotFound"), platform: "curseforge" };
    expect(buildDependencyNotice([notFound])).toEqual({
      hintOnly: false,
      lines: [{ key: "download.dependencyNotice.selectedFileNotFound", values: { platform: "CurseForge" } }],
    });
  });
});

describe("downloadRequiredDependencies", () => {
  it("downloads what it can and reports the rest", async () => {
    const resolution: ModDependencyResolution = {
      dependencies: [dependency("a"), dependency("b"), dependency("c")],
      unresolved: [unresolved("Fabric API", "noCompatibleFile")],
    };
    const download = vi.fn(async (found: ResolvedModDependency) => {
      if (found.projectName === "b") throw new Error("disk full");
      return 1;
    });
    vi.spyOn(console, "error").mockImplementation(() => {});

    const notice = await downloadRequiredDependencies(async () => resolution, download);
    expect(download.mock.calls.map(([found]) => found.projectName)).toEqual(["a", "b", "c"]);
    expect(notice).toEqual({
      hintOnly: false,
      lines: [
        { key: "download.dependencyNotice.startFailed", values: { names: "b" } },
        { key: "download.dependencyNotice.noCompatibleFile", values: { names: "Fabric API" } },
      ],
    });
  });

  it("reports a failed lookup instead of only logging it", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const download = vi.fn();
    const notice = await downloadRequiredDependencies(() => Promise.reject("Modrinth API returned 503"), download);
    expect(download).not.toHaveBeenCalled();
    expect(notice).toEqual({
      hintOnly: false,
      lines: [{ key: "download.dependencyNotice.commandFailed", values: { error: "Modrinth API returned 503" } }],
    });
  });

  it("stays quiet when everything was started", async () => {
    const notice = await downloadRequiredDependencies(
      async () => ({ dependencies: [dependency("a")], unresolved: [] }),
      async () => 1,
    );
    expect(notice).toBeNull();
  });
});
