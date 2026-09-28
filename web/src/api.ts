// thin client for the immich compatible api served under `/api`.

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

export async function api<T>(method: string, path: string, body?: unknown): Promise<T> {
  const response = await fetch(`/api${path}`, {
    method,
    credentials: "same-origin",
    headers: body === undefined ? undefined : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });

  const text = await response.text();
  const data = text ? JSON.parse(text) : undefined;

  if (!response.ok) {
    throw new ApiError(response.status, data?.message ?? response.statusText);
  }

  return data as T;
}

export type ServerConfig = {
  loginPageMessage: string;
  oauthButtonText: string;
  isInitialized: boolean;
  externalDomain: string;
  trashDays: number;
  mapDarkStyleUrl: string;
  mapLightStyleUrl: string;
};

export type ServerFeatures = {
  oauth: boolean;
  oauthAutoLaunch: boolean;
  passwordLogin: boolean;
  sidecar: boolean;
  smartSearch: boolean;
  duplicateDetection: boolean;
  facialRecognition: boolean;
  ocr: boolean;
  trash: boolean;
  email: boolean;
  map: boolean;
  reverseGeocoding: boolean;
  realtimeTranscoding?: boolean;
};

export type User = {
  id: string;
  name: string;
  email: string;
  profileImagePath: string;
  avatarColor: string;
  profileChangedAt: string;
  isAdmin: boolean;
  oauthId: string;
  createdAt: string;
  updatedAt: string;
  deletedAt: string | null;
  storageLabel: string | null;
  shouldChangePassword: boolean;
  quotaSizeInBytes: number | null;
  quotaUsageInBytes: number | null;
  status: "active" | "removing" | "deleted";
};

export type LoginResponse = {
  accessToken: string;
  userId: string;
  userEmail: string;
  name: string;
  isAdmin: boolean;
  shouldChangePassword: boolean;
};

export type Session = {
  id: string;
  createdAt: string;
  updatedAt: string;
  current: boolean;
  deviceType: string;
  deviceOS: string;
  appVersion: string | null;
};

export const auth = {
  login: (email: string, password: string) => api<LoginResponse>("POST", "/auth/login", { email, password }),
  logout: () => api<{ redirectUri: string }>("POST", "/auth/logout"),
  oauthAuthorize: (redirectUri: string) => api<{ url: string }>("POST", "/oauth/authorize", { redirectUri }),
  oauthCallback: (url: string) => api<LoginResponse>("POST", "/oauth/callback", { url }),
  oauthLink: (url: string) => api<User>("POST", "/oauth/link", { url }),
  oauthUnlink: () => api<User>("POST", "/oauth/unlink"),
};

export const sessions = {
  list: () => api<Session[]>("GET", "/sessions"),
  remove: (id: string) => api<void>("DELETE", `/sessions/${id}`),
  removeOthers: () => api<void>("DELETE", "/sessions"),
};

// the logged in user, or `null` when the session is missing or expired.
export async function currentUser(): Promise<User | null> {
  try {
    return await api<User>("GET", "/users/me");
  } catch (error) {
    if (error instanceof ApiError && error.status === 401) return null;
    throw error;
  }
}
