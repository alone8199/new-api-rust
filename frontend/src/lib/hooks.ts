/**
 * 列表数据 hook：把「分页 + 搜索 + 刷新」三件事收在一处。
 *
 * 为什么不直接在页面里写 useQuery：每个列表页都要拼 query string、维护页码、
 * 变更后 invalidate。抽出来之后页面只剩「列定义 + 表单」。
 */
import { useCallback, useMemo, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api, type PageQuery, type Paged } from './api';
import { useToast } from '@/components/ui';

export interface UseListOptions {
  /** 列表接口路径，如 `/api/token/` */
  path: string;
  /** 额外的固定过滤条件 */
  params?: PageQuery;
  pageSize?: number;
  /** 为 false 时不请求（例如未登录、无权限） */
  enabled?: boolean;
  /** queryKey 前缀，用于跨页面失效；默认取 path */
  key?: string;
}

export function useList<T>({
  path,
  params,
  pageSize = 20,
  enabled = true,
  key,
}: UseListOptions) {
  const [page, setPage] = useState(1);
  const [keyword, setKeyword] = useState('');

  const query = useQuery({
    queryKey: [key ?? path, page, pageSize, keyword, params],
    queryFn: () =>
      api.get<Paged<T>>(path, {
        p: page,
        page_size: pageSize,
        keyword: keyword || undefined,
        ...(params ?? {}),
      }),
    enabled,
    // 列表页切回来时重新拉，避免看到过期的额度/状态
    staleTime: 10_000,
    placeholderData: (prev) => prev,
  });

  const search = useCallback((kw: string) => {
    setKeyword(kw);
    setPage(1);
  }, []);

  return {
    rows: query.data?.items,
    total: query.data?.total,
    loading: query.isLoading || query.isFetching,
    page,
    pageSize,
    keyword,
    setPage,
    search,
    refetch: query.refetch,
    error: query.error,
  };
}

/** 统一封装「提交后提示 + 刷新列表」。 */
export function useAction<TVars, TResult = unknown>(
  fn: (vars: TVars) => Promise<TResult>,
  opts?: {
    success?: string | ((r: TResult) => string);
    invalidate?: string[];
    onDone?: (r: TResult) => void;
  },
) {
  const qc = useQueryClient();
  const { push } = useToast();

  return useMutation({
    mutationFn: fn,
    onSuccess: (r) => {
      if (opts?.success) {
        push(typeof opts.success === 'function' ? opts.success(r) : opts.success, 'success');
      }
      for (const k of opts?.invalidate ?? []) {
        void qc.invalidateQueries({ queryKey: [k] });
      }
      opts?.onDone?.(r);
    },
    onError: (e: Error) => {
      push(e.message || '操作失败', 'error');
    },
  });
}

/** 表单状态：受控值 + 局部更新 + 重置。 */
export function useForm<T extends object>(initial: T) {
  const [value, setValue] = useState<T>(initial);
  const set = useCallback(<K extends keyof T>(k: K, v: T[K]) => {
    setValue((prev) => ({ ...prev, [k]: v }));
  }, []);
  const reset = useCallback((next?: T) => setValue(next ?? initial), [initial]);
  const patch = useCallback((p: Partial<T>) => setValue((prev) => ({ ...prev, ...p })), []);
  return useMemo(() => ({ value, set, patch, reset }), [value, set, patch, reset]);
}
