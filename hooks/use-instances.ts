"use client";

import { useState, useEffect, useCallback, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { InstanceData } from "@/types";

interface UseInstancesReturn {
  instances: InstanceData[];
  loading: boolean;
  error: string | null;
  refetch: () => void;
}

// 首页卸载与实例详情页挂载之间可能重叠。仅复用进行中的扫描：这样可以
// 消除首次跳转的并发读取，同时不会让之后的版本安装结果被长期缓存。
const inFlightInstanceScans = new Map<string, Promise<InstanceData[]>>();

function loadInstances(instancesPath: string): Promise<InstanceData[]> {
  const pending = inFlightInstanceScans.get(instancesPath);
  if (pending) return pending;

  const request = invoke<InstanceData[]>("vm_scan_instances", {
    instancesPath,
  });
  inFlightInstanceScans.set(instancesPath, request);

  void request.then(
    () => {
      if (inFlightInstanceScans.get(instancesPath) === request) {
        inFlightInstanceScans.delete(instancesPath);
      }
    },
    () => {
      if (inFlightInstanceScans.get(instancesPath) === request) {
        inFlightInstanceScans.delete(instancesPath);
      }
    }
  );

  return request;
}

/** 扫描结果与它所属的目录放在一起，路径切换后旧目录的结果不会被当成新目录的。 */
interface InstanceScan {
  path: string | undefined;
  instances: InstanceData[];
  loading: boolean;
  error: string | null;
}

const NO_INSTANCES: InstanceData[] = [];
const NO_SCAN: InstanceScan = { path: undefined, instances: NO_INSTANCES, loading: false, error: null };

/**
 * 扫描 instances 目录，返回所有实例的结构化信息。
 *
 * 返回值始终属于当前的 `instancesPath`：切换目录后、新目录扫描完成之前，
 * `instances` 为空且 `loading` 为 true；新目录扫描失败时也不会留下旧目录的实例。
 * 同一目录 refetch 期间继续返回上一次的列表。
 *
 * @param instancesPath  instances 目录的绝对路径（如 `<minecraftPath>/instance`）。
 *                       为空字符串或 undefined 时不发起请求。
 */
export function useInstances(instancesPath?: string): UseInstancesReturn {
  const path = instancesPath || undefined;
  const [scan, setScan] = useState<InstanceScan>(NO_SCAN);
  const requestIdRef = useRef(0);

  const fetch = useCallback(async () => {
    const requestId = ++requestIdRef.current;
    if (!path) {
      setScan(NO_SCAN);
      return;
    }

    const previousOf = (prev: InstanceScan) => (prev.path === path ? prev.instances : NO_INSTANCES);
    setScan((prev) => ({ path, instances: previousOf(prev), loading: true, error: null }));
    try {
      const data = await loadInstances(path);
      if (requestId === requestIdRef.current) {
        setScan({ path, instances: data, loading: false, error: null });
      }
    } catch (e) {
      if (requestId === requestIdRef.current) {
        setScan((prev) => ({ path, instances: previousOf(prev), loading: false, error: String(e) }));
      }
    }
  }, [path]);

  useEffect(() => {
    void fetch();
    return () => {
      requestIdRef.current += 1;
    };
  }, [fetch]);

  // 路径刚切换的那一次渲染里 effect 还没执行，scan 仍是旧目录的结果。
  const isCurrent = scan.path === path;

  return {
    instances: isCurrent ? scan.instances : NO_INSTANCES,
    loading: isCurrent ? scan.loading : path !== undefined,
    error: isCurrent ? scan.error : null,
    refetch: () => {
      void fetch();
    },
  };
}
