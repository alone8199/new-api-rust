/**
 * 请求层。
 *
 * 三件事必须在这里统一处理，散到页面里就一定会有页面漏：
 * 1. **Cookie**：会话走 HttpOnly Cookie，所有请求带 `credentials: 'include'`；
 * 2. **错误体**：管理面 `{success,message,code}`、中继面 `{error:{...}}` 两种形状；
 * 3. **401**：清登录态并跳登录页，避免用户对着空白页面发呆。
 */

export interface ApiEnvelope<T> {
  success: boolean;
  message: string;
  data: T;
}

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  constructor(message: string, status: number, code = '') {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
  }
  get isAuth() {
    return this.status === 401;
  }
  get isForbidden() {
    return this.status === 403;
  }
}

type Query = Record<string, string | number | boolean | undefined | null>;

export function buildQuery(q?: Query): string {
  if (!q) return '';
  const sp = new URLSearchParams();
  for (const [k, v] of Object.entries(q)) {
    if (v === undefined || v === null || v === '') continue;
    sp.set(k, String(v));
  }
  const s = sp.toString();
  return s ? `?${s}` : '';
}

/** 401 时的回调。由 AuthProvider 注册，避免 lib 层依赖 React。 */
let onUnauthorized: (() => void) | null = null;
export function setUnauthorizedHandler(fn: (() => void) | null) {
  onUnauthorized = fn;
}

async function parseError(resp: Response): Promise<ApiError> {
  let message = `请求失败（HTTP ${resp.status}）`;
  let code = '';
  try {
    const body = (await resp.json()) as Record<string, unknown>;
    if (typeof body.message === 'string' && body.message) {
      message = body.message;
    } else if (body.error && typeof body.error === 'object') {
      const err = body.error as Record<string, unknown>;
      if (typeof err.message === 'string') message = err.message;
      if (typeof err.code === 'string') code = err.code;
    }
    if (typeof body.code === 'string') code = body.code;
  } catch {
    /* 非 JSON 响应（网关 HTML 错误页），保留默认文案 */
  }
  return new ApiError(message, resp.status, code);
}

async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  const init: RequestInit = {
    method,
    credentials: 'include',
    headers: { Accept: 'application/json' },
  };
  if (body !== undefined) {
    init.headers = { ...init.headers, 'Content-Type': 'application/json' };
    init.body = JSON.stringify(body);
  }

  let resp: Response;
  try {
    resp = await fetch(path, init);
  } catch (e) {
    throw new ApiError(
      `网络错误：${e instanceof Error ? e.message : '无法连接服务器'}`,
      0,
      'network_error',
    );
  }

  if (resp.status === 401) {
    onUnauthorized?.();
    throw await parseError(resp);
  }
  if (!resp.ok) throw await parseError(resp);
  if (resp.status === 204) return undefined as T;

  const text = await resp.text();
  if (!text) return undefined as T;
  const json = JSON.parse(text) as ApiEnvelope<T> | T;
  if (json && typeof json === 'object' && 'success' in (json as object)) {
    const env = json as ApiEnvelope<T>;
    if (!env.success) throw new ApiError(env.message || '操作失败', resp.status);
    return env.data;
  }
  return json as T;
}

export const api = {
  get: <T>(path: string, q?: Query) => request<T>('GET', path + buildQuery(q)),
  post: <T>(path: string, body?: unknown) => request<T>('POST', path, body),
  put: <T>(path: string, body?: unknown) => request<T>('PUT', path, body),
  del: <T>(path: string) => request<T>('DELETE', path),
};

/** 分页响应。后端所有列表都返回 `{items,total}`。 */
export interface Paged<T> {
  items: T[];
  total: number;
}

export interface PageQuery extends Query {
  p?: number;
  page_size?: number;
  keyword?: string;
}
