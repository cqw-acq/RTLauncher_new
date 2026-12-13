import type { Account } from "@/types";

export interface SkinCapeManagerProps {
  account: Account;
  onClose: () => void;
}

export type TabType = "skins" | "capes";

export function normalizeTextureUrl(url?: string | null): string {
  if (!url) return "";
  if (url.startsWith("http://")) {
    return "https://" + url.slice(7);
  }
  return url;
}
