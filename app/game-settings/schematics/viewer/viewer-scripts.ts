declare global {
  interface Window {
    deepslate: any;
    glMatrix: any;
    deepslateResources: any;
    loadDeepslateResources: (image: HTMLImageElement) => any;
    readLitematicFromNBTData: (nbtdata: any) => any;
    getMaterialList: (litematic: any) => Record<string, number>;
    structureFromLitematic: (litematic: any, y_min?: number, y_max?: number) => any;
    setStructure: (structure: any, reset_view?: boolean) => void;
    render: () => void;
    createRenderCanvas: (canvas: HTMLCanvasElement) => void;
    destroyRenderCanvas: () => void;
    structureLitematic: any;
  }
}

export function loadScript(src: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const existing = document.querySelector(`script[src="${src}"]`);
    if (existing) { resolve(); return; }
    const script = document.createElement("script");
    script.src = src;
    script.onload = () => resolve();
    script.onerror = () => reject(new Error(`Failed to load ${src}`));
    document.head.appendChild(script);
  });
}

async function loadScriptAsUMD(src: string, globalName: string): Promise<void> {
  const resp = await fetch(src);
  if (!resp.ok) throw new Error(`HTTP ${resp.status} fetching ${src}`);
  const code = await resp.text();
  const factory = new Function("module", "exports", "define", "global", "window", "self", `${code}\n; return module.exports;`);
  const module = { exports: {} as any };
  const exports = module.exports;
  const define = (deps: any, factoryFn: any) => {
    const args = deps.map((d: string) => d === "exports" ? exports : (window as any)[d.replace(/^\.\//, "")] || {});
    module.exports = factoryFn ? factoryFn(...args) : deps;
  };
  (define as any).amd = true;
  const ctx = typeof window !== "undefined" ? window : typeof self !== "undefined" ? self : globalThis;
  const result = factory.call(ctx, module, exports, define, ctx, window || ctx, self || ctx);
  const exposed = result && Object.keys(result).length ? result : (module.exports && Object.keys(module.exports).length ? module.exports : null);
  if (exposed && !(window as any)[globalName]) {
    (window as any)[globalName] = exposed;
  }
}

export const LOCAL_FILES = [
  { name: "assets.js", path: "/schematic-viewer/assets.js" },
  { name: "deepslate.js", path: "/schematic-viewer/deepslate.js" },
  { name: "gl-matrix-min.js", path: "/schematic-viewer/gl-matrix-min.js" },
];

const CDN_URLS = [
  "https://cdn.jsdelivr.net/npm",
  "https://unpkg.com",
  "https://unpkg.zhimg.com",
];

export async function fetchWithFallback(path: string, localPath?: string): Promise<string> {
  if (localPath) {
    try {
      const resp = await fetch(localPath);
      if (resp.ok) return await resp.text();
    } catch {}
  }
  for (const base of CDN_URLS) {
    try {
      const resp = await fetch(`${base}${path}`);
      if (resp.ok) return await resp.text();
    } catch {}
  }
  throw new Error(`All sources (local + CDN) failed for ${path}`);
}

export async function loadScriptFallback(path: string, localPath?: string, ensureGlobal?: string): Promise<void> {
  if (localPath) {
    try {
      if (ensureGlobal) {
        await loadScriptAsUMD(localPath, ensureGlobal);
      } else {
        await loadScript(localPath);
      }
      return;
    } catch {}
  }
  for (const base of CDN_URLS) {
    try {
      if (ensureGlobal) {
        await loadScriptAsUMD(`${base}${path}`, ensureGlobal);
      } else {
        await loadScript(`${base}${path}`);
      }
      return;
    } catch {}
  }
  throw new Error(`All sources (local + CDN) failed for ${path}`);
}
