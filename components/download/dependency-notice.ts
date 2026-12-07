import type { TranslationKey } from "@/components/i18n/use-i18n";

export interface ResolvedModDependency {
  projectId: string;
  projectSlug: string;
  projectName: string;
  downloadUrl: string;
}

export type UnresolvedDependencyReason =
  | "lookupFailed"
  | "noCompatibleFile"
  | "limitReached"
  | "selectedFileNotFound"
  | "fileNameConflict";

export interface UnresolvedModDependency {
  platform: string;
  projectId: string;
  name: string;
  reason: UnresolvedDependencyReason;
  detail?: string;
}

/** Answer of `get_modrinth_required_dependencies` / `get_curseforge_required_dependencies`. */
export interface ModDependencyResolution {
  dependencies: ResolvedModDependency[];
  unresolved: UnresolvedModDependency[];
}

export interface DependencyNoticeLine {
  key: Extract<TranslationKey, `download.dependencyNotice.${string}`>;
  values: Record<string, string>;
}

export interface DependencyNotice {
  /** Only dependencies without a compatible file: a hint, not a failure. */
  hintOnly: boolean;
  lines: DependencyNoticeLine[];
}

/** The notice of one downloaded file. */
export interface FileDependencyNotice extends DependencyNotice {
  /** The file, as named in the notice's title. */
  file: string;
}

/** `notices` with the one for `file` replaced by `notice`, or removed when it is `null`. */
export function withFileNotice(
  notices: FileDependencyNotice[],
  file: string,
  notice: DependencyNotice | null,
): FileDependencyNotice[] {
  const others = notices.filter((entry) => entry.file !== file);
  return notice ? [...others, { ...notice, file }] : others;
}

/**
 * Numbers the download attempts of each file. Dependencies resolve after the
 * download has started, so attempts can finish out of order; only the latest
 * attempt of a file may report.
 */
export function createAttemptTracker() {
  let next = 0;
  const latest = new Map<string, number>();
  return {
    start(file: string): number {
      next += 1;
      latest.set(file, next);
      return next;
    },
    isLatest(file: string, attempt: number): boolean {
      return latest.get(file) === attempt;
    },
  };
}

const MAX_LISTED_NAMES = 5;

function listNames(names: string[]): string {
  const listed = names.slice(0, MAX_LISTED_NAMES).join(", ");
  return names.length > MAX_LISTED_NAMES ? `${listed} +${names.length - MAX_LISTED_NAMES}` : listed;
}

/** What to tell the user, or `null` when every dependency is taken care of. */
export function buildDependencyNotice(
  unresolved: UnresolvedModDependency[],
  failedToStart: ResolvedModDependency[] = [],
): DependencyNotice | null {
  const lines: DependencyNoticeLine[] = [];
  const missing = unresolved.find((entry) => entry.reason === "selectedFileNotFound");
  if (missing) {
    const platform = missing.platform === "curseforge" ? "CurseForge" : "Modrinth";
    lines.push({ key: "download.dependencyNotice.selectedFileNotFound", values: { platform } });
  }
  const addNames = (key: DependencyNoticeLine["key"], names: string[]) => {
    if (names.length > 0) lines.push({ key, values: { names: listNames(names) } });
  };
  const namesFor = (reason: UnresolvedDependencyReason) =>
    unresolved
      .filter((entry) => entry.reason === reason)
      .map((entry) => (reason === "fileNameConflict" && entry.detail ? `${entry.name} (${entry.detail})` : entry.name));
  addNames("download.dependencyNotice.lookupFailed", namesFor("lookupFailed"));
  addNames("download.dependencyNotice.limitReached", namesFor("limitReached"));
  addNames("download.dependencyNotice.fileNameConflict", namesFor("fileNameConflict"));
  addNames("download.dependencyNotice.startFailed", failedToStart.map((dependency) => dependency.projectName));
  const failures = lines.length;
  addNames("download.dependencyNotice.noCompatibleFile", namesFor("noCompatibleFile"));
  return lines.length > 0 ? { hintOnly: failures === 0, lines } : null;
}

/**
 * Downloads every dependency `resolve` finds; one that fails does not stop the
 * others. Returns what to tell the user, including when `resolve` itself fails.
 */
export async function downloadRequiredDependencies(
  resolve: () => Promise<ModDependencyResolution>,
  download: (dependency: ResolvedModDependency) => Promise<unknown>,
): Promise<DependencyNotice | null> {
  let resolution: ModDependencyResolution;
  try {
    resolution = await resolve();
  } catch (error) {
    console.warn("Failed to resolve required mod dependencies:", error);
    const message = error instanceof Error ? error.message : String(error);
    return {
      hintOnly: false,
      lines: [{ key: "download.dependencyNotice.commandFailed", values: { error: message } }],
    };
  }
  const started = await Promise.all(
    resolution.dependencies.map(async (dependency) => {
      try {
        await download(dependency);
        return true;
      } catch (error) {
        console.error(`Failed to download dependency ${dependency.projectName}:`, error);
        return false;
      }
    }),
  );
  return buildDependencyNotice(
    resolution.unresolved,
    resolution.dependencies.filter((_, index) => !started[index]),
  );
}
