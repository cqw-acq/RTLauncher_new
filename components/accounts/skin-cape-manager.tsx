"use client";

import { useEffect, useState, useRef } from "react";
import { AnimatePresence, motion } from "framer-motion";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import {
  msGetSkinsAndCapes,
  msUploadSkin,
  msActivateSkin,
  msDeleteSkin,
  msSetActiveCape,
  msSilentRefreshAccount,
  microsoftProbeAccountLogin,
  fetchTextureImageBase64,
  type MCSkinInfo,
  type MCCapeInfo,
} from "@/lib/auth";
import { X, RefreshCw, Shirt, AlertCircle } from "lucide-react";
import { overlayFade, scaleIn } from "@/lib/motion";
import { cn } from "@/lib/utils";
import { useAccountContext } from "@/components/accounts/account-provider";
import {
  normalizeTextureUrl,
  type SkinCapeManagerProps,
  type TabType,
} from "@/components/accounts/skin-cape-manager-helpers";
import { SkinUploadPanel } from "@/components/accounts/skin-upload-panel";
import { SkinList } from "@/components/accounts/skin-list";
import { CapeList } from "@/components/accounts/cape-list";

export function SkinCapeManager({ account: initialAccount, onClose }: SkinCapeManagerProps) {
  const { updateProfile } = useAccountContext();
  const [account, setAccount] = useState(initialAccount);
  const [tab, setTab] = useState<TabType>("skins");
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [skins, setSkins] = useState<MCSkinInfo[]>([]);
  const [capes, setCapes] = useState<MCCapeInfo[]>([]);
  const [failedSkinIds, setFailedSkinIds] = useState<Record<string, boolean>>({});
  const [failedCapeIds, setFailedCapeIds] = useState<Record<string, boolean>>({});
  const [textureBase64Map, setTextureBase64Map] = useState<Record<string, string>>({});
  const [uploadPreview, setUploadPreview] = useState<string | null>(null);
  const [uploadVariant, setUploadVariant] = useState<"classic" | "slim">("classic");
  const [busyAction, setBusyAction] = useState<string | null>(null); // 正在执行的操作 ID

  const fileInputRef = useRef<HTMLInputElement>(null);

  // 异步预拉取并缓存纹理图片的 base64，彻底解决跨域及直连 Mojang 贴图失败的问题
  const prefetchTextures = (skinList: MCSkinInfo[], capeList: MCCapeInfo[]) => {
    const urlsToFetch = [
      ...skinList.map((s) => s.url),
      ...capeList.map((c) => c.url),
    ].filter(Boolean);

    urlsToFetch.forEach(async (url) => {
      try {
        const base64Data = await fetchTextureImageBase64(url);
        if (base64Data) {
          setTextureBase64Map((prev) => ({ ...prev, [url]: base64Data }));
        }
      } catch (err) {
        console.warn(`[SkinCapeManager] 获取纹理 Base64 失败 (${url}):`, err);
      }
    });
  };

  // 加载皮肤/披风列表 —— 调用【公共函数 microsoftProbeAccountLogin】
  // 保证和 AccountProvider 启动时的账号有效性检测逻辑 100% 一致
  const loadProfile = async (retryWithRefresh = true) => {
    setLoading(true);
    setErrorMsg(null);
    try {
      const probe = await microsoftProbeAccountLogin(account.accessToken);
      if (probe.ok) {
        const loadedSkins = (probe.profile.skins || []).map((s) => ({ ...s, url: normalizeTextureUrl(s.url) }));
        const loadedCapes = (probe.profile.capes || []).map((c) => ({ ...c, url: normalizeTextureUrl(c.url) }));
        setSkins(loadedSkins);
        setCapes(loadedCapes);
        prefetchTextures(loadedSkins, loadedCapes);
        setLoading(false);
      } else {
        // 如果是 401 错误且允许重试，尝试静默刷新 Token
        if (retryWithRefresh && (probe.error.includes("401") || probe.error.includes("Unauthorized"))) {
          console.log("[SkinCapeManager] Token 可能过期 (401)，尝试静默刷新...");
          try {
            const newInfo = await msSilentRefreshAccount(account.id);
            // 更新本地状态和全局状态
            const updatedAccount = { 
              ...account, 
              accessToken: newInfo.access_token,
              name: newInfo.name,
              skinUrl: normalizeTextureUrl(newInfo.skin_url) 
            };
            setAccount(updatedAccount);
            updateProfile(account.id, { 
              accessToken: newInfo.access_token,
              name: newInfo.name,
              skinUrl: normalizeTextureUrl(newInfo.skin_url) 
            });
            // 用新 Token 重新加载 (不再重试)
            const secondProbe = await microsoftProbeAccountLogin(newInfo.access_token);
            if (secondProbe.ok) {
              const loadedSkins = (secondProbe.profile.skins || []).map((s) => ({ ...s, url: normalizeTextureUrl(s.url) }));
              const loadedCapes = (secondProbe.profile.capes || []).map((c) => ({ ...c, url: normalizeTextureUrl(c.url) }));
              setSkins(loadedSkins);
              setCapes(loadedCapes);
              prefetchTextures(loadedSkins, loadedCapes);
              setLoading(false);
              return;
            } else {
              setErrorMsg(secondProbe.error);
            }
          } catch (refreshErr) {
            console.error("[SkinCapeManager] 静默刷新失败:", refreshErr);
            setErrorMsg("登录已失效，请重新登录账号");
          }
        } else {
          setErrorMsg(probe.error);
        }
        setLoading(false);
      }
    } catch (e) {
      setErrorMsg(e instanceof Error ? e.message : String(e));
      setLoading(false);
    }
  };

  useEffect(() => {
    loadProfile();
  }, [account.accessToken]);

  // 处理文件选择 -> 预览并转 base64
  const handleFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    if (!file.name.toLowerCase().endsWith(".png")) {
      setErrorMsg("仅支持 PNG 格式的皮肤文件");
      return;
    }
    const reader = new FileReader();
    reader.onload = (ev) => {
      const result = ev.target?.result;
      if (typeof result === "string") {
        setUploadPreview(result);
      }
    };
    reader.readAsDataURL(file);
  };

  // 上传皮肤
  const handleUpload = async () => {
    if (!uploadPreview || !account.accessToken) return;
    // 剥离 data:image/png;base64, 前缀，只传纯 base64
    const base64Only = uploadPreview.replace(/^data:image\/\w+;base64,/, "");
    setBusyAction("upload");
    setErrorMsg(null);
    try {
      await msUploadSkin(account.accessToken, base64Only, uploadVariant);
      setUploadPreview(null);
      if (fileInputRef.current) fileInputRef.current.value = "";
      // 上传成功后刷新列表
      await loadProfile();
    } catch (e: any) {
      const msg = e instanceof Error ? e.message : String(e);
      // 如果上传时 401，尝试刷新一次 Token 并重试上传
      if (msg.includes("401") || msg.includes("Unauthorized")) {
        console.log("[SkinCapeManager] 上传时 Token 过期，尝试静默刷新并重试...");
        try {
          const newInfo = await msSilentRefreshAccount(account.id);
          const updatedAccount = { ...account, accessToken: newInfo.access_token };
          setAccount(updatedAccount);
          updateProfile(account.id, { accessToken: newInfo.access_token });
          // 重试上传
          await msUploadSkin(newInfo.access_token, base64Only, uploadVariant);
          setUploadPreview(null);
          if (fileInputRef.current) fileInputRef.current.value = "";
          await loadProfile();
          return;
        } catch (refreshErr) {
          setErrorMsg("登录已失效，请重新登录后再上传");
        }
      } else {
        setErrorMsg(msg);
      }
    } finally {
      setBusyAction(null);
    }
  };

  // 激活指定皮肤
  const handleActivateSkin = async (skinId: string, variant: string) => {
    if (!account.accessToken) return;
    setBusyAction(`activate-${skinId}`);
    setErrorMsg(null);
    try {
      await msActivateSkin(account.accessToken, skinId, variant as "classic" | "slim");
      await loadProfile();
    } catch (e: any) {
      const msg = e instanceof Error ? e.message : String(e);
      if (msg.includes("401") || msg.includes("Unauthorized")) {
        try {
          const newInfo = await msSilentRefreshAccount(account.id);
          setAccount({ ...account, accessToken: newInfo.access_token });
          updateProfile(account.id, { accessToken: newInfo.access_token });
          await msActivateSkin(newInfo.access_token, skinId, variant as "classic" | "slim");
          await loadProfile();
          return;
        } catch {
          setErrorMsg("会话过期，请重新登录");
        }
      } else {
        setErrorMsg(msg);
      }
    } finally {
      setBusyAction(null);
    }
  };

  // 删除皮肤
  const handleDeleteSkin = async (skinId: string) => {
    if (!account.accessToken) return;
    if (!confirm("确认删除此皮肤？删除后无法恢复")) return;
    setBusyAction(`delete-${skinId}`);
    setErrorMsg(null);
    try {
      await msDeleteSkin(account.accessToken, skinId);
      await loadProfile();
    } catch (e: unknown) {
      setErrorMsg(e instanceof Error ? e.message : String(e));
    } finally {
      setBusyAction(null);
    }
  };

  // 设置激活披风
  const handleSetCape = async (capeId: string) => {
    if (!account.accessToken) return;
    setBusyAction(`cape-${capeId}`);
    setErrorMsg(null);
    try {
      await msSetActiveCape(account.accessToken, capeId);
      await loadProfile();
    } catch (e: any) {
      const msg = e instanceof Error ? e.message : String(e);
      if (msg.includes("401") || msg.includes("Unauthorized")) {
        try {
          const newInfo = await msSilentRefreshAccount(account.id);
          setAccount({ ...account, accessToken: newInfo.access_token });
          updateProfile(account.id, { accessToken: newInfo.access_token });
          await msSetActiveCape(newInfo.access_token, capeId);
          await loadProfile();
          return;
        } catch {
          setErrorMsg("会话过期，请重新登录");
        }
      } else {
        setErrorMsg(msg);
      }
    } finally {
      setBusyAction(null);
    }
  };

  // 取消激活披风
  const handleDeactivateCape = async () => {
    if (!account.accessToken) return;
    setBusyAction("cape-deactivate");
    setErrorMsg(null);
    try {
      await msSetActiveCape(account.accessToken, "");
      await loadProfile();
    } catch (e: unknown) {
      setErrorMsg(e instanceof Error ? e.message : String(e));
    } finally {
      setBusyAction(null);
    }
  };

  const activeSkinId = skins.find((s) => s.state === "ACTIVE")?.id;
  const activeCapeId = capes.find((c) => c.state === "ACTIVE")?.id;

  return (
    <AnimatePresence>
      <div className="fixed inset-0 z-[70] flex items-center justify-center">
        <motion.div
          variants={overlayFade}
          initial="initial"
          animate="animate"
          exit="exit"
          className="absolute inset-0 bg-black/60 backdrop-blur-sm"
          onClick={onClose}
        />
        <motion.div
          variants={scaleIn}
          initial="initial"
          animate="animate"
          exit="exit"
          className="relative z-10 w-full max-w-3xl mx-4"
        >
          <Card className="shadow-2xl">
            <CardHeader className="flex flex-row items-center justify-between">
              <div className="flex items-center gap-3">
                <Shirt className="size-5 text-primary" />
                <CardTitle className="text-lg">
                  皮肤与披风 — {account.name}
                </CardTitle>
              </div>
              <div className="flex items-center gap-1">
                <Button
                  variant="ghost"
                  size="icon-sm"
                  onClick={() => loadProfile()}
                  disabled={loading}
                  title="刷新"
                >
                  <RefreshCw className={cn("size-4", loading && "animate-spin")} />
                </Button>
                <Button variant="ghost" size="icon-sm" onClick={onClose}>
                  <X className="size-4" />
                </Button>
              </div>
            </CardHeader>

            <CardContent className="space-y-4">
              {/* Tab 切换 */}
              <div className="flex gap-2 border-b">
                <button
                  type="button"
                  onClick={() => setTab("skins")}
                  className={cn(
                    "px-4 py-2 text-sm font-medium border-b-2 transition-colors",
                    tab === "skins"
                      ? "border-primary text-primary"
                      : "border-transparent text-muted-foreground hover:text-foreground"
                  )}
                >
                  皮肤 ({skins.length})
                </button>
                <button
                  type="button"
                  onClick={() => setTab("capes")}
                  className={cn(
                    "px-4 py-2 text-sm font-medium border-b-2 transition-colors",
                    tab === "capes"
                      ? "border-primary text-primary"
                      : "border-transparent text-muted-foreground hover:text-foreground"
                  )}
                >
                  披风 ({capes.length})
                </button>
              </div>

              {/* 错误信息 */}
              {errorMsg && (
                <div className="text-sm text-destructive bg-destructive/10 rounded-md px-3 py-2">
                  {errorMsg}
                </div>
              )}

              {/* 加载中 */}
              {loading && (
                <div className="text-center text-sm text-muted-foreground py-8">
                  正在加载皮肤与披风信息...
                </div>
              )}

              {/* 皮肤 Tab */}
              {!loading && tab === "skins" && (
                <div className="space-y-4">
                  {/* 上传皮肤 */}
                  <SkinUploadPanel
                    fileInputRef={fileInputRef}
                    handleFileChange={handleFileChange}
                    uploadPreview={uploadPreview}
                    uploadVariant={uploadVariant}
                    setUploadVariant={setUploadVariant}
                    handleUpload={handleUpload}
                    busyAction={busyAction}
                  />

                  {/* 皮肤列表 */}
                  <SkinList
                    skins={skins}
                    activeSkinId={activeSkinId}
                    busyAction={busyAction}
                    failedSkinIds={failedSkinIds}
                    setFailedSkinIds={setFailedSkinIds}
                    textureBase64Map={textureBase64Map}
                    handleActivateSkin={handleActivateSkin}
                    handleDeleteSkin={handleDeleteSkin}
                  />
                </div>
              )}

              {/* 披风 Tab */}
              {!loading && tab === "capes" && (
                <div className="space-y-4">
                  {/* 取消激活按钮 */}
                  {activeCapeId && (
                    <div className="flex items-center justify-between border rounded-lg p-3 bg-muted/30">
                      <div className="text-sm">
                        当前已装备披风：
                        <span className="font-medium text-primary">
                          {capes.find((c) => c.id === activeCapeId)?.alias || "未命名披风"}
                        </span>
                      </div>
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={handleDeactivateCape}
                        disabled={busyAction !== null}
                      >
                        {busyAction === "cape-deactivate" ? (
                          <RefreshCw className="size-3.5 mr-1 animate-spin" />
                        ) : null}
                        卸下披风
                      </Button>
                    </div>
                  )}

                  <CapeList
                    capes={capes}
                    activeCapeId={activeCapeId}
                    busyAction={busyAction}
                    failedCapeIds={failedCapeIds}
                    setFailedCapeIds={setFailedCapeIds}
                    textureBase64Map={textureBase64Map}
                    handleSetCape={handleSetCape}
                  />
                </div>
              )}
            </CardContent>
          </Card>
        </motion.div>
      </div>
    </AnimatePresence>
  );
}