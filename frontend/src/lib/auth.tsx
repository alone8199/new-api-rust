/**
 * 登录态。
 *
 * 单一事实源是 HttpOnly Cookie（前端读不到，也不需要读）。启动时打一次
 * `/api/user/self`：成功即已登录，401 即游客。这样刷新页面不会闪一下登录页。
 */
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from 'react';
import { api, setUnauthorizedHandler, ApiError } from './api';
import type { User } from './types';
import { ROLE } from './types';

interface AuthState {
  user: User | null;
  /** 首次鉴权是否完成（避免未登录时闪屏） */
  ready: boolean;
  login: (username: string, password: string, remember?: boolean) => Promise<void>;
  register: (payload: RegisterPayload) => Promise<void>;
  logout: () => Promise<void>;
  refresh: () => Promise<void>;
  /** 细粒度权限判断 */
  can: (perm: string) => boolean;
  isAdmin: boolean;
  isRoot: boolean;
}

export interface RegisterPayload {
  username: string;
  password: string;
  email?: string;
  verification_code?: string;
  aff_code?: string;
}

const AuthContext = createContext<AuthState | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [user, setUser] = useState<User | null>(null);
  const [ready, setReady] = useState(false);

  const refresh = useCallback(async () => {
    try {
      const u = await api.get<User>('/api/user/self');
      setUser(u);
    } catch (e) {
      if (e instanceof ApiError && (e.status === 401 || e.status === 403)) {
        setUser(null);
      } else {
        // 网络异常时不要误清登录态，保持上一次的快照
        console.warn('获取登录态失败', e);
      }
    } finally {
      setReady(true);
    }
  }, []);

  useEffect(() => {
    setUnauthorizedHandler(() => setUser(null));
    void refresh();
    return () => setUnauthorizedHandler(null);
  }, [refresh]);

  const login = useCallback(async (username: string, password: string, remember = false) => {
    const resp = await api.post<{ user: User }>('/api/user/login', {
      username,
      password,
      remember,
    });
    setUser(resp.user);
  }, []);

  const register = useCallback(async (payload: RegisterPayload) => {
    const resp = await api.post<{ user: User }>('/api/user/register', payload);
    setUser(resp.user);
  }, []);

  const logout = useCallback(async () => {
    try {
      await api.post('/api/user/logout');
    } finally {
      setUser(null);
    }
  }, []);

  const value = useMemo<AuthState>(() => {
    const perms = new Set(user?.permissions ?? []);
    return {
      user,
      ready,
      login,
      register,
      logout,
      refresh,
      can: (perm: string) => perms.has(perm),
      isAdmin: (user?.role ?? 0) >= ROLE.ADMIN,
      isRoot: (user?.role ?? 0) >= ROLE.ROOT,
    };
  }, [user, ready, login, register, logout, refresh]);

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthState {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error('useAuth 必须在 <AuthProvider> 内使用');
  return ctx;
}
