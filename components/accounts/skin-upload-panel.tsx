"use client";

import { Button } from "@/components/ui/button";
import { Check, Upload, RefreshCw, Sparkles } from "lucide-react";

export function SkinUploadPanel({
  fileInputRef,
  handleFileChange,
  uploadPreview,
  uploadVariant,
  setUploadVariant,
  handleUpload,
  busyAction,
}: {
  fileInputRef: React.RefObject<HTMLInputElement | null>;
  handleFileChange: (e: React.ChangeEvent<HTMLInputElement>) => void;
  uploadPreview: string | null;
  uploadVariant: "classic" | "slim";
  setUploadVariant: React.Dispatch<React.SetStateAction<"classic" | "slim">>;
  handleUpload: () => Promise<void>;
  busyAction: string | null;
}) {
  return (
    <div className="border-2 border-dashed rounded-lg p-4 bg-muted/30">
      <div className="flex flex-col sm:flex-row items-center gap-4">
        <div className="flex-1 w-full">
          <input
            ref={fileInputRef}
            type="file"
            accept="image/png"
            className="hidden"
            onChange={handleFileChange}
          />
          <div className="flex items-center gap-3">
            {uploadPreview ? (
              <img
                src={uploadPreview}
                alt="皮肤预览"
                className="size-16 rounded-md bg-muted object-contain border shadow-sm"
              />
            ) : (
              <div className="size-16 rounded-md bg-muted flex items-center justify-center border">
                <Sparkles className="size-6 text-muted-foreground" />
              </div>
            )}
            <div className="flex-1 min-w-0">
              <p className="text-sm font-medium">上传新皮肤</p>
              <p className="text-xs text-muted-foreground">
                选择 64x64 或 64x32 的 PNG 皮肤图片
              </p>
              <div className="flex flex-wrap items-center gap-2 mt-2">
                <Button
                  size="sm"
                  onClick={() => fileInputRef.current?.click()}
                >
                  <Upload className="size-4 mr-1" />
                  选择文件
                </Button>
                {uploadPreview && (
                  <>
                    <div className="flex items-center gap-2 text-xs">
                      <label className="flex items-center gap-1 cursor-pointer">
                        <input
                          type="radio"
                          name="skin-variant"
                          value="classic"
                          checked={uploadVariant === "classic"}
                          onChange={() => setUploadVariant("classic")}
                        />
                        <span>经典</span>
                      </label>
                      <label className="flex items-center gap-1 cursor-pointer">
                        <input
                          type="radio"
                          name="skin-variant"
                          value="slim"
                          checked={uploadVariant === "slim"}
                          onChange={() => setUploadVariant("slim")}
                        />
                        <span>细胳膊</span>
                      </label>
                    </div>
                    <Button
                      size="sm"
                      variant="default"
                      onClick={handleUpload}
                      disabled={busyAction !== null}
                    >
                      {busyAction === "upload" ? (
                        <RefreshCw className="size-4 mr-1 animate-spin" />
                      ) : (
                        <Check className="size-4 mr-1" />
                      )}
                      上传并使用
                    </Button>
                  </>
                )}
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
