/**
 * AccountProvider 用到的类型、常量和纯辅助函数（账号数据的解析、转换、持久化），不依赖 React state。
 */
import type { Account, AuthType } from "@/types";
import type {
  AccountInfo,
  LittleSkinAccount,
  ThirdPartyAccountList,
  DeviceCodeInfo,
} from "@/lib/auth";

export type LoginState = "idle" | "loading" | "error";

export type AccountContextType = {
  profiles: Account[];
  selectedProfile: Account | null;
  selectProfile: (acc: Account) => void;
  removeProfile: (id: string) => void;
  /** 更新单个账户信息（例如刷新皮肤URL） */
  updateProfile: (id: string, patch: Partial<Account>) => void;
  /** LittleSkin OAuth 登录 */
  loginWithLittleSkin: () => Promise<boolean>;
  /** LittleSkin 账号密码登录（PCL2 风格，无需浏览器），返回玩家列表 */
  loginWithLittleSkinCredentials: (
    username: string,
    password: string
  ) => Promise<LittleSkinAccount[]>;
  /** 选择 LittleSkin 角色后添加账户 */
  addLittleSkinAccount: (account: LittleSkinAccount) => void;
  /** 第三方 Yggdrasil 登录 */
  loginWithThirdParty: (
    url: string,
    user: string,
    pwd: string
  ) => Promise<ThirdPartyAccountList>;
  /** 添加离线账户 */
  addOfflineAccount: (name: string) => void;
  /** 选择第三方角色后添加账户 */
  addThirdPartyAccount: (
    profile: { id: string; name: string },
    accessToken: string,
    yggdrasilUrl: string,
  ) => void;
  /** 微软正版登录 —— 返回 DeviceCodeInfo 后由前端展示，后台继续轮询 */
  loginWithMicrosoft: () => Promise<DeviceCodeInfo>;
  /** 取消微软正版登录（用户关闭对话框时调用） */
  cancelMicrosoftLogin: () => void;
  loginState: LoginState;
  loginError: string | null;
  /**
   * 自动弹出的强制微软登录 DeviceCode。
   * 启动器打开时，如果数据库有正版账号且 access_token 失效、refresh_token 也无法刷新，
   * 会自动发起一次微软正版登录流程，并将 DeviceCode 信息存于此状态，UI 层应自动弹出登录对话框展示。
   * UI 使用后应调用 clearForcedMicrosoftDeviceCode() 清理。
   */
  forcedMicrosoftDeviceCode: DeviceCodeInfo | null;
  /** 是否进入"强制登录"模式：弹窗不可关闭、不可切换 tab，必须完成微软登录 */
  forcedMicrosoftLoginMode: boolean;
  /** 强制登录的原因说明（展示给玩家） */
  forcedMicrosoftLoginMessage: string | null;
  /** 清理强制微软登录的 DeviceCode 状态（登录对话框关闭时调用）*/
  clearForcedMicrosoftDeviceCode: () => void;
  /** 手动打开登录对话框（AccountSwitcher 里"添加账户"按钮点下时设为 true；关闭时设为 false） */
  manualLoginOpen: boolean;
  setManualLoginOpen: (open: boolean) => void;
};

export const AUTH_TYPE_LABELS: Record<AuthType, string> = {
  littleskin: "LittleSkin 登录",
  third_party: "第三方登录",
  offline: "离线登录",
  microsoft: "正版登录",
};

const STORAGE_KEY_PROFILES = "rtl_accounts";
const STORAGE_KEY_SELECTED = "rtl_selected_account_id";

export function loadProfiles(): Account[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY_PROFILES);
    if (raw) return JSON.parse(raw) as Account[];
  } catch {}
  return [];
}

export function loadSelectedId(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY_SELECTED);
  } catch {}
  return null;
}

export function saveProfiles(profiles: Account[]): void {
  try {
    localStorage.setItem(STORAGE_KEY_PROFILES, JSON.stringify(profiles));
  } catch {}
}

export function saveSelectedId(selectedProfile: Account | null): void {
  try {
    if (selectedProfile) {
      localStorage.setItem(STORAGE_KEY_SELECTED, selectedProfile.id);
    } else {
      localStorage.removeItem(STORAGE_KEY_SELECTED);
    }
  } catch {}
}

// 通用：Promise 硬超时包装器（避免网络慢时整段流程卡住）
export const withTimeout = <T,>(p: Promise<T>, ms: number, tag: string): Promise<T> =>
  Promise.race<T>([
    p,
    new Promise<T>((_, rej) => setTimeout(() => rej(new Error(`${tag}_TIMEOUT`)), ms)),
  ]);

export function toLittleSkinAccount(account: LittleSkinAccount): Account {
  return {
    id: `ls-${account.uuid}`,
    name: account.name,
    uuid: account.uuid,
    authType: "littleskin",
    status: "LittleSkin 登录",
    accessToken: account.access_token,
    yggdrasilUrl: "https://littleskin.cn/api/yggdrasil",
    skinUrl: account.skin_url ?? undefined,
  };
}

export function toMicrosoftAccount(info: AccountInfo, avatarSrc: string | null): Account {
  return {
    id: `ms-${info.uuid}`,
    name: info.name,
    uuid: info.uuid,
    authType: "microsoft",
    status: AUTH_TYPE_LABELS.microsoft,
    accessToken: info.access_token,
    skinUrl: avatarSrc ?? undefined,
  };
}

export function generateOfflineUuid(name: string): string {
  // 基于玩家名生成稳定的 UUID v3（离线认证不需要真实 token）
  const hashStr = `OfflinePlayer:${name}`;
  let h1 = 0xdeadbeef ^ hashStr.length;
  let h2 = 0x41c6ce57 ^ hashStr.length;
  for (let i = 0; i < hashStr.length; i++) {
    const ch = hashStr.charCodeAt(i);
    h1 = Math.imul(h1 ^ ch, 2654435761);
    h2 = Math.imul(h2 ^ ch, 1597334677);
  }
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507);
  h1 = Math.imul(h1 ^ (h2 >>> 13), 3266489909);
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507);
  const hex = (n: number, len: number) => (n >>> 0).toString(16).padStart(len, "0");
  const generatedUuid = `${hex(h1, 8)}-${hex(h2 >>> 16, 4)}-${hex((h2 & 0x0fff) | 0x3000, 4)}-${hex((h2 >>> 8) & 0xffff, 4)}-${hex(h1 & 0xffffffff, 8)}${hex(h2, 8)}`.substring(0, 36);
  return generatedUuid;
}
