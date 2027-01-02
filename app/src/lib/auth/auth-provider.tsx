'use client';

import { type QueryClient, useQuery, useQueryClient } from '@tanstack/react-query';
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useSyncExternalStore,
  type ReactNode,
} from 'react';
import { getMe, logout } from '@/lib/api/auth';
import { ApiError } from '@/lib/api/client';
import { useServerUrl } from '@/lib/api/server-url';
import { desktopReady } from '@/lib/desktop/state';
import { useI18n } from '@/lib/i18n/i18n-provider';
import { isDesktop } from '@/lib/platform';
import { subscribeStorage } from '@/lib/storage';
import type { ClientDto, LoginResponse, MeDto, Permission, UserDto } from '@/types/api';
import { getStoredToken, storeToken } from './token';

/**
 * `starting`: the page has not read the browser yet (prerendering and hydration). `loading`: a session
 * exists and `/auth/me` is on its way. `anonymous`: there is no session, or the server ended it.
 * `unreachable`: a session exists but the server did not answer.
 */
export type AuthStatus = 'starting' | 'anonymous' | 'loading' | 'authenticated' | 'unreachable';

interface AuthContextValue {
  status: AuthStatus;
  user: UserDto | null;
  client: ClientDto | null;
  /** What the profile of a person of the team allows (docs/permissions.md). Empty for a client user. */
  permissions: readonly Permission[];
  /** False for a person of the team who sees only some clients or projects. */
  scopeAll: boolean;
  /** Stores the session of a sign-in or an accepted invitation. The caller sends the person home. */
  signIn: (response: LoginResponse) => void;
  /** Ends the session on the server when it can be reached, and forgets it on this device. */
  signOut: () => Promise<void>;
  /** Puts a changed account into the cache, so the header and the language follow the change. */
  replaceUser: (user: UserDto) => void;
  /** Asks the server for the account again after the server could not be reached. */
  retry: () => void;
}

const NO_PERMISSIONS: readonly Permission[] = [];

const AuthContext = createContext<AuthContextValue | null>(null);

/** `undefined` until the browser has been read; then the stored token, or null when there is none. */
type StoredToken = string | null | undefined;

function readToken(): StoredToken {
  // The desktop app learns its session from the shell at start: until then the session is unknown, not absent.
  if (isDesktop() && !desktopReady()) {
    return undefined;
  }
  return getStoredToken();
}

function unreadToken(): StoredToken {
  return undefined;
}

function meQueryKey(serverUrl: string, token: StoredToken) {
  return ['auth', 'me', serverUrl, token ?? null] as const;
}

/** Queries that describe the server rather than an account stay cached when the account changes. */
const SERVER_QUERY_KEYS = new Set(['health', 'meta']);

/** Drops every cached answer that may belong to the previous account. */
function forgetAccountData(queryClient: QueryClient): void {
  queryClient.removeQueries({
    predicate: (query) => !SERVER_QUERY_KEYS.has(String(query.queryKey[0])),
  });
}

/**
 * Holds the session and the signed-in account (docs/SPEC.md section 4). The token lives in localStorage
 * and `/auth/me` is cached per server address and token. The route guards read `status` and decide where
 * the person goes.
 */
export function AuthProvider({ children }: { children: ReactNode }) {
  const queryClient = useQueryClient();
  const { setLocale } = useI18n();
  const serverUrl = useServerUrl();
  const token = useSyncExternalStore(subscribeStorage, readToken, unreadToken);

  const me = useQuery({
    queryKey: meQueryKey(serverUrl, token),
    queryFn: getMe,
    enabled: typeof token === 'string',
    retry: false,
  });
  const refetch = me.refetch;
  const account = typeof token === 'string' ? me.data : undefined;

  let status: AuthStatus;
  if (token === undefined) {
    status = 'starting';
  } else if (token === null) {
    status = 'anonymous';
  } else if (account) {
    status = 'authenticated';
  } else if (me.error instanceof ApiError && me.error.status === 401) {
    status = 'anonymous';
  } else if (me.isError) {
    status = 'unreachable';
  } else {
    status = 'loading';
  }

  // The language saved in the profile applies on every visit and on every device.
  const profileLocale = account?.user.locale ?? null;
  useEffect(() => {
    if (profileLocale !== null) {
      setLocale(profileLocale);
    }
  }, [profileLocale, setLocale]);

  // When the session ends, nothing cached may stay for the account that was signed in.
  const previousToken = useRef<StoredToken>(undefined);
  useEffect(() => {
    if (typeof previousToken.current === 'string' && token === null) {
      forgetAccountData(queryClient);
    }
    previousToken.current = token;
  }, [token, queryClient]);

  const signIn = useCallback(
    (response: LoginResponse) => {
      forgetAccountData(queryClient);
      storeToken(response.token);
    },
    [queryClient],
  );

  const signOut = useCallback(async () => {
    if (getStoredToken() !== null) {
      try {
        await logout();
      } catch {
        // The server could not be reached, or it had already ended the session. This device forgets it anyway.
      }
    }
    storeToken(null);
  }, []);

  const replaceUser = useCallback(
    (user: UserDto) => {
      queryClient.setQueryData<MeDto>(meQueryKey(serverUrl, token), (old) =>
        old ? { ...old, user } : old,
      );
    },
    [queryClient, serverUrl, token],
  );

  const retry = useCallback(() => {
    void refetch();
  }, [refetch]);

  const value = useMemo<AuthContextValue>(
    () => ({
      status,
      user: status === 'authenticated' ? (account?.user ?? null) : null,
      client: status === 'authenticated' ? (account?.client ?? null) : null,
      permissions:
        status === 'authenticated' ? (account?.permissions ?? NO_PERMISSIONS) : NO_PERMISSIONS,
      scopeAll: status === 'authenticated' && (account?.scope_all ?? false),
      signIn,
      signOut,
      replaceUser,
      retry,
    }),
    [status, account, signIn, signOut, replaceUser, retry],
  );

  return <AuthContext value={value}>{children}</AuthContext>;
}

export function useAuth(): AuthContextValue {
  const context = useContext(AuthContext);
  if (!context) {
    throw new Error('useAuth must be used inside AuthProvider');
  }
  return context;
}

/**
 * The signed-in account, for components rendered below a route guard. The guard renders its children
 * only while the session is authenticated, so the account is always there.
 */
export function useCurrentUser(): UserDto {
  const { user } = useAuth();
  if (!user) {
    throw new Error('useCurrentUser must be used below a route guard');
  }
  return user;
}

/**
 * Says whether the signed-in person holds a permission (docs/permissions.md). It only shapes the screen: the server checks
 * every request again.
 */
export function useCan(): (permission: Permission) => boolean {
  const { permissions } = useAuth();
  return useCallback((permission: Permission) => permissions.includes(permission), [permissions]);
}
