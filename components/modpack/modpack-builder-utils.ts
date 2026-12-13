// =============================================================================
// 搜索结果数据结构
// =============================================================================

export type CategoryId = "mod" | "modpack" | "resourcepack" | "shaders" | "datapack" | "worlds";

export interface SearchHit {
  slug: string;
  title: string;
  description?: string;
  iconUrl?: string;
  downloads?: number;
  categories?: string[];
  game_versions?: string[];
  updated?: string;
  author?: string;
  source: "modrinth" | "curseforge";
  project_type?: string;
  external_url?: string;
  client_side?: "required" | "optional" | "unsupported";
  server_side?: "required" | "optional" | "unsupported";
}

// =============================================================================
// CurseForge API Key
// =============================================================================

const CURSEFORGE_API_KEY = "$2a$10$VTAFCxje5a1Jkqv0aGWjQ.fULedAEPctDqppOkNMRVv.edVnG7KQ6";
export const CURSEFORGE_HEADERS = {
  "x-api-key": CURSEFORGE_API_KEY,
  Accept: "application/json",
  "User-Agent": "RTLauncher/1.0",
};
export const MODRINTH_HEADERS = {
  Accept: "application/json",
  "User-Agent": "RTLauncher/1.0",
};

export interface ParsedModrinthVersion {
  id: string;
  project_id: string;
  version_number: string;
  game_versions: string[];
  loaders: string[];
  files: Array<{
    url: string;
    filename: string;
    primary: boolean;
    size: number;
    hashes: { sha1: string; sha512: string; sha256?: string };
  }>;
  date_published: string;
  version_type: string;
  dependencies: Array<{
    version_id?: string | null;
    project_id?: string | null;
    dependency_type: string;
  }>;
}

function pickPrimaryFile(v: any): ParsedModrinthVersion["files"][number] | null {
  if (!v || !Array.isArray(v.files) || v.files.length === 0) return null;
  const primary = v.files.find((f: any) => f.primary === true);
  return primary || v.files[0];
}

export function defaultSubfolderForCategory(cat: CategoryId, projectType?: string): string {
  const t = (projectType || cat).toLowerCase();
  if (t.startsWith("modpack")) return "";
  if (t.startsWith("resourcepack") || t === "resource pack") return "resourcepacks";
  if (t.startsWith("shader")) return "shaderpacks";
  if (t.startsWith("datapack") || t === "data pack") return "datapacks";
  if (t.startsWith("world")) return "saves";
  return "mods";
}

export function parseModrinthVersion(v: any): ParsedModrinthVersion | null {
  const primary = pickPrimaryFile(v);
  if (!primary || !v?.id) return null;
  return {
    id: String(v.id),
    project_id: String(v.project_id || ""),
    version_number: String(v.version_number || ""),
    game_versions: Array.isArray(v.game_versions) ? v.game_versions : [],
    loaders: Array.isArray(v.loaders) ? v.loaders : [],
    files: [primary],
    date_published: String(v.date_published || ""),
    version_type: String(v.version_type || "release"),
    dependencies: Array.isArray(v.dependencies) ? v.dependencies : [],
  };
}

export function environmentRequirementLabel(
  value: "required" | "optional" | "unsupported",
): string {
  if (value === "required") return "必须";
  if (value === "optional") return "可选";
  return "不支持";
}

// =============================================================================
// MC 版本：模糊匹配
// =============================================================================

export function findBestMatchingVersion(
  query: string,
  versions: { id: string; type: string; releaseDate: string }[],
): { id: string; type: string; releaseDate: string } | null {
  const q = query.trim().toLowerCase();
  if (!q) return null;
  // 1) 精确匹配
  const exact = versions.find((v) => v.id.toLowerCase() === q);
  if (exact) return exact;
  // 2) 前缀匹配（优先 release）
  const prefixMatches = versions.filter((v) => v.id.toLowerCase().startsWith(q));
  if (prefixMatches.length > 0) {
    const release = prefixMatches.find((v) => v.type === "release");
    return release || prefixMatches[0];
  }
  // 3) 包含匹配
  const contains = versions.filter((v) => v.id.toLowerCase().includes(q));
  if (contains.length > 0) {
    const release = contains.find((v) => v.type === "release");
    return release || contains[0];
  }
  return null;
}
