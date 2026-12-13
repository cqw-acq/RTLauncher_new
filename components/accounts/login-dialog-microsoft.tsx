"use client";

import { Button } from "@/components/ui/button";
import { Loader2, Check, Copy } from "lucide-react";
import type { DeviceCodeInfo } from "@/lib/auth";

/** 微软正版登录：还没拿到验证码时的视图（强制模式下只显示等待或错误） */
export function MicrosoftLoginStart({
  forcedMode,
  loginError,
  isLoading,
  handleMicrosoft,
}: {
  forcedMode: boolean;
  loginError: string | null;
  isLoading: boolean;
  handleMicrosoft: () => void;
}) {
  return (
    forcedMode ? (
      // 🔴 强制登录模式下：没有 device_code 说明正在等待后端 msRequestDeviceCode 返回，
      // 或获取失败，直接显示 loading（或错误信息 + 文字说明），不让玩家点按钮。
      <div className="space-y-4">
        <p className="text-sm text-muted-foreground">
          正在为你准备微软账号授权验证码，请稍候…
        </p>
        {!loginError ? (
          <div className="rounded-lg border border-amber-500/30 bg-amber-500/5 p-4 space-y-3">
            <div className="flex items-center justify-center gap-2 text-amber-600 dark:text-amber-400">
              <Loader2 className="size-5 animate-spin" />
              <span className="text-sm font-medium">正在获取验证码…</span>
            </div>
            <p className="text-xs text-center text-muted-foreground">
              如果长时间无响应，请检查网络后重启启动器。
            </p>
          </div>
        ) : (
          <div className="rounded-lg border border-destructive/40 bg-destructive/5 p-4 space-y-3">
            <p className="text-sm text-destructive">{loginError}</p>
            <p className="text-xs text-muted-foreground">
              此弹窗无法关闭，请确保网络连接正常后重启启动器重试。
            </p>
          </div>
        )}
      </div>
    ) : (
      // 正常（非强制）添加账户流程：显示"使用微软账户登录"按钮
      <div className="space-y-4">
        <p className="text-sm text-muted-foreground">
          使用微软账户进行正版登录，点击下方按钮获取验证码。
        </p>
        <Button
          className="w-full"
          onClick={handleMicrosoft}
          disabled={isLoading}
        >
          {isLoading ? (
            <>
              <Loader2 className="size-4 mr-2 animate-spin" />
              获取验证码中…
            </>
          ) : (
            "使用微软账户登录"
          )}
        </Button>
      </div>
    )
  );
}

/** 微软正版登录：显示验证码 */
export function MicrosoftDeviceCodeView({
  msDeviceCode,
  codeCopied,
  setCodeCopied,
}: {
  msDeviceCode: DeviceCodeInfo;
  codeCopied: boolean;
  setCodeCopied: (copied: boolean) => void;
}) {
  return (
    <div className="space-y-4">
      <p className="text-sm text-muted-foreground">
        请在浏览器中访问以下网址，并输入验证码完成授权：
      </p>
      <div className="rounded-lg border bg-muted/50 p-4 text-center space-y-3">
        <p className="text-xs text-muted-foreground">访问网址</p>
        <a
          href={msDeviceCode.verification_uri}
          target="_blank"
          rel="noreferrer"
          className="text-sm font-medium text-primary underline underline-offset-4 hover:text-primary/80"
        >
          {msDeviceCode.verification_uri}
        </a>
        <p className="text-xs text-muted-foreground mt-3">输入验证码</p>
        <div className="flex items-center justify-center gap-2">
          <p className="text-2xl font-bold tracking-widest font-mono">
            {msDeviceCode.user_code}
          </p>
          <button
            type="button"
            onClick={() => {
              navigator.clipboard.writeText(msDeviceCode.user_code).then(() => setCodeCopied(true));
            }}
            className="text-muted-foreground hover:text-foreground transition-colors"
            title="复制验证码"
          >
            {codeCopied ? <Check className="size-4 text-green-500" /> : <Copy className="size-4" />}
          </button>
        </div>
        {codeCopied && (
          <p className="text-xs text-green-500">已复制到剪贴板</p>
        )}
      </div>
      <div className="flex items-center justify-center gap-2 text-sm text-muted-foreground">
        <Loader2 className="size-4 animate-spin" />
        等待授权完成…
      </div>
    </div>
  );
}
