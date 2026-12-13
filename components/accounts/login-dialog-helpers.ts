import type { DeviceCodeInfo } from "@/lib/auth";

export type LoginTab = "microsoft" | "littleskin" | "third_party" | "offline";

export interface LoginDialogProps {
  open: boolean;
  onClose: () => void;
  /** 外部传入的"强制登录 DeviceCode"（启动器自动检测账号失效时使用） */
  forcedDeviceCode?: DeviceCodeInfo | null;
  /** 当强制登录 DeviceCode 展示完成（登录成功/取消/关闭）后调用，清理外部状态 */
  onForcedDeviceCodeConsumed?: () => void;
  /** 是否为强制登录模式：不能关闭弹窗、不能切换 tab，必须完成微软登录才会消失 */
  forcedMode?: boolean;
  /** 强制登录的原因提示（显示在顶部警告条） */
  forcedMessage?: string | null;
}
