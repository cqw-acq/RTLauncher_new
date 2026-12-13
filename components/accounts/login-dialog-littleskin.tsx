"use client";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Loader2, User } from "lucide-react";
import { cancelLittleSkinLogin } from "@/lib/auth";
import type { LittleSkinAccount } from "@/lib/auth";

/** LittleSkin 登录：账号密码输入（PCL2 风格，无需浏览器） */
export function LittleSkinCredentialsForm({
  lsUsername,
  setLsUsername,
  lsPassword,
  setLsPassword,
  isLoading,
  lsOauthWaiting,
  handleLittleSkinCredentials,
  handleLittleSkin,
}: {
  lsUsername: string;
  setLsUsername: (value: string) => void;
  lsPassword: string;
  setLsPassword: (value: string) => void;
  isLoading: boolean;
  lsOauthWaiting: boolean;
  handleLittleSkinCredentials: () => void;
  handleLittleSkin: () => void;
}) {
  return (
    <div className="space-y-3">
      <p className="text-sm text-muted-foreground">
        使用 LittleSkin 账号密码直接登录，无需打开浏览器。
      </p>
      <div className="space-y-1.5">
        <Label htmlFor="ls-username">邮箱 / 用户名</Label>
        <Input
          id="ls-username"
          placeholder="your@email.com"
          value={lsUsername}
          onChange={(e) => setLsUsername(e.target.value)}
          disabled={isLoading}
        />
      </div>
      <div className="space-y-1.5">
        <Label htmlFor="ls-password">密码</Label>
        <Input
          id="ls-password"
          type="password"
          placeholder="你的 LittleSkin 密码"
          value={lsPassword}
          onChange={(e) => setLsPassword(e.target.value)}
          disabled={isLoading}
        />
      </div>
      <Button
        className="w-full"
        onClick={handleLittleSkinCredentials}
        disabled={
          isLoading ||
          !lsUsername.trim() ||
          !lsPassword.trim()
        }
      >
        {isLoading ? (
          <>
            <Loader2 className="size-4 mr-2 animate-spin" />
            登录中…
          </>
        ) : (
          "使用 LittleSkin 账号登录"
        )}
      </Button>
      <div className="pt-2 border-t border-border">
        <Button
          variant="ghost"
          size="sm"
          className="w-full text-xs text-muted-foreground hover:text-foreground"
          onClick={handleLittleSkin}
          disabled={isLoading}
        >
          改为使用 OAuth 浏览器登录
        </Button>
      </div>
      {lsOauthWaiting && (
        <div className="space-y-1.5 rounded-lg border border-border p-3">
          <p className="text-xs text-muted-foreground">
            请在浏览器中完成授权。
          </p>
          <Button
            variant="outline"
            size="sm"
            className="w-full"
            onClick={() => {
              void cancelLittleSkinLogin().catch(() => {});
            }}
          >
            取消登录
          </Button>
        </div>
      )}
    </div>
  );
}

/** LittleSkin 登录：选择玩家角色 */
export function LittleSkinProfilePicker({
  lsProfiles,
  handleSelectLittleSkinProfile,
  setLsProfiles,
}: {
  lsProfiles: LittleSkinAccount[];
  handleSelectLittleSkinProfile: (profile: LittleSkinAccount) => void;
  setLsProfiles: (profiles: LittleSkinAccount[] | null) => void;
}) {
  return (
    <div className="space-y-3">
      <p className="text-sm text-muted-foreground">
        请选择要使用的玩家角色：
      </p>
      {lsProfiles.map((profile) => (
        <button
          key={profile.uuid}
          type="button"
          className="flex w-full items-center gap-3 rounded-xl p-3 text-left transition-colors hover:bg-accent"
          onClick={() =>
            handleSelectLittleSkinProfile(profile)
          }
        >
          <div className="size-8 rounded-full bg-primary/10 flex items-center justify-center">
            <User className="size-4" />
          </div>
          <div>
            <p className="text-sm font-medium">
              {profile.name}
            </p>
            <p className="text-xs text-muted-foreground font-mono">
              {profile.uuid}
            </p>
          </div>
        </button>
      ))}
      <Button
        variant="ghost"
        className="w-full"
        onClick={() => setLsProfiles(null)}
      >
        返回
      </Button>
    </div>
  );
}
