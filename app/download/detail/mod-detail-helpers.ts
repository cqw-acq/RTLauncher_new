import { invoke } from "@tauri-apps/api/core";

export const openExternalUrl = async (url: string) => {
  try {
    await invoke("open_external", { url });
  } catch (err) {
    console.error("Failed to open URL:", err);
    if (typeof window !== "undefined") {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  }
};

export interface ModFiles {
  [mcVersion: string]: Array<[string[], string]>;
}

export interface LiveModDetail {
  slug: string;
  title: string;
  description?: string;
  body?: string;
  iconUrl?: string;
  projectType?: string;
  downloads?: number;
  categories?: string[];
  gameVersions?: string[];
  latestVersions?: string[];
  updated?: string;
  author?: string;
  source: 'modrinth' | 'curseforge' | 'both';
  sources: {
    modrinth: { ok: boolean; url?: string; error?: string };
    curseforge: { ok: boolean; url?: string; error?: string };
  };
  modrinthUrl?: string;
  curseforgeUrl?: string;
  mcmodUrl?: string;
  classId?: number;
}

export interface ParsedFile {
  tags: string[];
  cleanTags: string[];
  url: string;
  isRelease: boolean;
  hasForge: boolean;
  hasFabric: boolean;
  hasNeoForge: boolean;
  hasQuilt: boolean;
  hasLiteLoader: boolean;
  hasOrnithe: boolean;
  loaderLabel: string;
  versionLabel: string;
  serverLabel: string;
}

export function decodeUriSafe(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

/** CurseForge classId -> 项目类型（用于推断非 Modrinth 项目的类型） */
export function classIdToProjectType(classId: number): string {
  switch (classId) {
    case 6: return "mod";
    case 12: return "resourcepack";
    case 6552: return "shader";
    case 6945: return "datapack";
    case 6949: return "datapack";
    case 17: return "world";
    case 4471: return "modpack";
    case 4473: return "modpack";
    default: return "mod";
  }
}

export function cleanFileName(name: string): string {
  if (!name) return name;
  let s = name;
  s = decodeUriSafe(s);
  s = s.replace(/\+/g, " ");
  s = s.replace(/_{2,}/g, " ").replace(/\.{2,}/g, ".");
  s = s.replace(/\s{2,}/g, " ").trim();
  return s;
}

export function formatDownloads(n?: number): string {
  if (n === undefined || n === null) return "";
  if (n >= 1_000_000) return (n / 1_000_000).toFixed(1).replace(/\.0$/, "") + "M";
  if (n >= 1_000) return (n / 1_000).toFixed(1).replace(/\.0$/, "") + "K";
  return String(n);
}

export function translateProjectType(pt?: string): string {
  if (!pt) return "Unknown";
  const lower = pt.toLowerCase();
  const map: Record<string, string> = {
    mod: "Mod",
    "minecraft mod": "Mod",
    modpack: "Modpack",
    "mod pack": "Modpack",
    resourcepack: "Resource Pack",
    "resource pack": "Resource Pack",
    "texture pack": "Resource Pack",
    shader: "Shader",
    shaders: "Shader",
    "shader pack": "Shader",
    datapack: "Data Pack",
    "data pack": "Data Pack",
    world: "World",
    worlds: "World",
  };
  return map[lower] ?? pt;
}

export function translateCategory(cat: string): string {
  const map: Record<string, string> = {
    "forge": "Forge",
    "fabric": "Fabric",
    "neoforge": "NeoForge",
    "quilt": "Quilt",
    "vanilla": "Vanilla",
    "utility": "Utility",
    "storage": "Storage",
    "decoration": "Decoration",
    "library": "Library",
    "library / api": "Library API",
    "api and library": "Library API",
    "magic": "Magic",
    "technology": "Technology",
    "tech": "Tech",
    "adventure": "Adventure",
    "adventure and rpg": "Adventure RPG",
    "rpg": "RPG",
    "world gen": "World Gen",
    "world generation": "World Generation",
    "dungeons and dimensions": "Dungeons & Dimensions",
    "dungeons": "Dungeons",
    "dimensions": "Dimensions",
    "entities": "Entities",
    "mobs": "Mobs",
    "food": "Food",
    "farming": "Farming",
    "energy": "Energy",
    "redstone": "Redstone",
    "automation": "Automation",
    "transport": "Transport",
    "buildcraft": "Building",
    "combat": "Combat",
    "armor, tools, and weapons": "Armor, Tools & Weapons",
    "armor, tools & weapons": "Armor, Tools & Weapons",
    "performance": "Performance",
    "optimization": "Optimization",
    "qol": "QoL",
    "quality of life": "Quality of Life",
    "information": "Information",
    "tweaks": "Tweaks",
    "cosmetic": "Cosmetic",
    "environmental": "Environmental",
    "biomes": "Biomes",
    "structures": "Structures",
    "miscellaneous": "Miscellaneous",
    "misc": "Misc",
  };
  const lower = cat.toLowerCase();
  return map[lower] ?? cat;
}

export function formatDateShort(iso?: string): string {
  if (!iso) return "";
  try {
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return "";
    const now = Date.now();
    const diffMs = now - d.getTime();
    const day = 24 * 60 * 60 * 1000;
    if (diffMs < day) return "Today";
    if (diffMs < 7 * day) return Math.round(diffMs / day) + " days ago";
    if (diffMs < 30 * day) return Math.round(diffMs / (7 * day)) + " weeks ago";
    if (diffMs < 365 * day) return Math.round(diffMs / (30 * day)) + " months ago";
    return Math.round(diffMs / (365 * day)) + " years ago";
  } catch {
    return "";
  }
}

export function isReleaseVersion(tags: string[]): boolean {
  const releaseKeywords = ["release", "Release", "RELEASE", "stable", "Stable", "final", "Final"];
  const betaKeywords = ["beta", "Beta", "test", "alpha", "Alpha", "snapshot", "Snapshot", "SNAPSHOT", "experimental", "Experimental", "dev", "DEV", "Dev"];

  for (const tag of tags) {
    const lowerTag = tag.toLowerCase();
    if (betaKeywords.some(k => lowerTag.includes(k.toLowerCase()))) {
      return false;
    }
  }
  for (const tag of tags) {
    const lowerTag = tag.toLowerCase();
    if (releaseKeywords.some(k => lowerTag.includes(k.toLowerCase()))) {
      return true;
    }
  }
  return true;
}

export function extractLoaderInfo(tags: string[]) {
  let hasForge = false;
  let hasFabric = false;
  let hasNeoForge = false;
  let hasQuilt = false;
  let hasLiteLoader = false;
  let hasOrnithe = false;
  let loaderLabel = "";
  let isServer = false;
  let isClient = false;

  for (const tag of tags) {
    const lower = tag.toLowerCase();
    if (lower === "server" || lower === "server-1" || lower.includes("server")) {
      isServer = true;
    } else if (lower.includes("neoforge") || lower.includes("neo")) {
      hasNeoForge = true;
      if (!loaderLabel) loaderLabel = "NeoForge";
    } else if (lower.includes("forge") && !lower.includes("neo")) {
      hasForge = true;
      if (!loaderLabel) loaderLabel = "Forge";
    } else if (lower.includes("fabric")) {
      hasFabric = true;
      if (!loaderLabel) loaderLabel = "Fabric";
    } else if (lower.includes("quilt")) {
      hasQuilt = true;
      if (!loaderLabel) loaderLabel = "Quilt";
    } else if (lower.includes("liteloader") || lower.includes("lite") || lower.includes("litemod")) {
      hasLiteLoader = true;
      if (!loaderLabel) loaderLabel = "LiteLoader";
    } else if (lower.includes("ornithe")) {
      hasOrnithe = true;
      if (!loaderLabel) loaderLabel = "Ornithe";
    } else if (lower === "client") {
      isClient = true;
    }
  }

  if (!loaderLabel) loaderLabel = "Universal";

  let serverLabel = "";
  if (isServer && isClient) {
    serverLabel = "Server + Client";
  } else if (isServer) {
    serverLabel = "Server";
  } else if (isClient) {
    serverLabel = "Client";
  }

  return { hasForge, hasFabric, hasNeoForge, hasQuilt, hasLiteLoader, hasOrnithe, loaderLabel, serverLabel };
}

export function extractVersionLabel(url: string, tags: string[]): string {
  // Exclude pure MC version formats: e.g., 1.21, 1.21.1, 1.20.4, etc.
  const isMcVersion = (s: string): boolean => {
    const trimmed = s.trim();
    // Pure numeric dot format: 1.x or 1.x.x
    return /^\d+\.\d+(\.\d+)?$/.test(trimmed);
  };

  // 1) First find real mod version number from tags (not pure MC version, with version characteristics)
  for (const tag of tags) {
    const clean = cleanFileName(tag);
    if (!clean || clean.length > 40) continue;
    // Accept: v1.2.3 / 2.0.1+mc1.21 / modname-1.2.3, etc.
    // Reject: pure MC version (e.g., 1.21, 1.20.4)
    if (/v?\d+\.\d+/.test(clean) && !isMcVersion(clean)) {
      return clean;
    }
  }

  // 2) Extract from URL filename
  try {
    const parts = url.split("/");
    const fileName = parts[parts.length - 1].split("?")[0];
    if (fileName.length > 0) {
      const simpleName = cleanFileName(fileName).replace(/\.[^.]+$/, "");
      if (simpleName.length > 0) {
        return simpleName.length > 60 ? simpleName.substring(0, 57) + "..." : simpleName;
      }
    }
  } catch {
    // ignore
  }

  // 3) Fallback: find first non-pure MC version numeric tag from tags
  for (const tag of tags) {
    const clean = cleanFileName(tag);
    if (!clean) continue;
    if (!isMcVersion(clean) && clean.length < 40) {
      return clean;
    }
  }

  return "Unknown Version";
}

export function cleanTags(tags: string[], mcVersion: string, loaderLabel: string, serverLabel: string): string[] {
  const skip = new Set<string>();
  skip.add(mcVersion.toLowerCase());
  skip.add("java");
  const loaders = ["forge", "fabric", "neoforge", "neo", "quilt", loaderLabel.toLowerCase()];
  for (const l of loaders) skip.add(l);
  const releases = ["release", "beta", "alpha", "snapshot", "stable", "experimental"];
  for (const r of releases) skip.add(r);
  skip.add("server");
  skip.add("client");
  const result: string[] = [];
  const seen = new Set<string>();
  for (const raw of tags) {
    const t = cleanFileName(raw);
    const lower = t.toLowerCase();
    if (seen.has(lower)) continue;
    if (!t || t.length === 0) continue;
    if (skip.has(lower)) continue;
    if (lower.startsWith("java") || /^java\s*\d+/i.test(t)) continue;
    if (/^\d+\.\d+(\.\d+)?$/.test(t.trim())) continue;
    if (t.length > 40) continue;
    result.push(t);
    seen.add(lower);
  }
  return result;
}

export function compareMinecraftVersionDescending(a: string, b: string): number {
  const parts = (version: string) => {
    const match = version.match(/^(\d+(?:\.\d+)+)/);
    return match ? match[1].split(".").map(Number) : null;
  };
  const aParts = parts(a);
  const bParts = parts(b);
  if (aParts && bParts) {
    const length = Math.max(aParts.length, bParts.length);
    for (let index = 0; index < length; index += 1) {
      const difference = (bParts[index] ?? 0) - (aParts[index] ?? 0);
      if (difference !== 0) return difference;
    }
  }
  return b.localeCompare(a, undefined, { numeric: true });
}
