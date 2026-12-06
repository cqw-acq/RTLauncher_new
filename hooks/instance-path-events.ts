"use client";

// 隔离标记变更的广播：启动侧写完标记后通知已挂载的 useInstancePath 重新解析目录。
// 单独一个文件，避免 useInstancePath 和 launch-provider 互相 import
// (PR #106 cqw-acq nit 4)

let isolationRevision = 0;
const listeners = new Set<() => void>();

/** 隔离标记变更后调用，已挂载的 useInstancePath 会重新解析 */
export function notifyIsolationChanged(): void {
  isolationRevision += 1;
  listeners.forEach((listener) => listener());
}

/** 订阅变更，返回取消订阅的函数 */
export function subscribeIsolationChanged(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function currentIsolationRevision(): number {
  return isolationRevision;
}
