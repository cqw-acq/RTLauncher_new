"use client";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { useI18n } from "@/components/i18n/use-i18n";

/** 用户的三种选择：取消时既不写标记也不启动 (PR #106 cqw-acq nit 4) */
export type IsolationChoice = "isolated" | "shared" | "cancel";

interface Props {
  open: boolean;
  instanceName: string;
  /** custom = 外部启动器把这个版本指到了别的目录，两个选项都用不到那个目录 */
  reason: "custom" | "content";
  onChoose: (choice: IsolationChoice) => void;
}

/** 版本隔离首次确认弹窗 */
export function IsolationConfirmDialog({ open, instanceName, reason, onChoose }: Props) {
  const { t } = useI18n();

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        // 点右上角 X 或按 ESC 一律当取消，不能默认记成「不隔离」
        if (!next) onChoose("cancel");
      }}
    >
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>{t("launch.provider.isolationConfirmTitle")}</DialogTitle>
        </DialogHeader>
        <div className="space-y-4 px-5 py-4">
          <p className="text-sm whitespace-pre-line text-muted-foreground">
            {t(
              reason === "custom"
                ? "launch.provider.isolationConfirmCustomMessage"
                : "launch.provider.isolationConfirmMessage",
              { instance: instanceName }
            )}
          </p>
          <div className="flex justify-end gap-2">
            <Button variant="ghost" onClick={() => onChoose("cancel")}>
              {t("launch.provider.isolationCancel")}
            </Button>
            <Button variant="outline" onClick={() => onChoose("shared")}>
              {t("launch.provider.isolationUseRoot")}
            </Button>
            <Button onClick={() => onChoose("isolated")}>
              {t("launch.provider.isolationUseIsolated")}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
