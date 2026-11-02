// thin client for the imora api served under `/api`.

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
  isOnboarded: boolean;
  externalDomain: string;
  trashDays: number;
  mapDarkStyleUrl: string;
  mapLightStyleUrl: string;
  /** the only key the maintenance server answers with. */
  maintenanceMode?: boolean;
};

export type ServerFeatures = {
  oauth: boolean;
  oauthAutoLaunch: boolean;
  passwordLogin: boolean;
  sidecar: boolean;
  smartSearch: boolean;
  /** smart search has a distance cutoff, so its results are a set the map can narrow to. */
  smartSearchHasCutoff?: boolean;
  duplicateDetection: boolean;
  facialRecognition: boolean;
  ocr: boolean;
  spatialScene?: boolean;
  trash: boolean;
  email: boolean;
  map: boolean;
  reverseGeocoding: boolean;
  realtimeTranscoding?: boolean;
  /** `POST /search/options` answers, with a count per filter option. */
  searchOptions?: boolean;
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
  /** the group whose members' faces are recognised together, only `/users/me` has it. */
  clusterGroupId?: string;
};

export type LoginResponse = {
  accessToken: string;
  userId: string;
  userEmail: string;
  name: string;
  isAdmin: boolean;
  shouldChangePassword: boolean;
  isOnboarded: boolean;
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
  /** a one time code the imora app trades for its own session. */
  appCode: (codeChallenge: string, redirectUri: string) =>
    api<{ code: string }>("POST", "/auth/app/code", { codeChallenge, redirectUri }),
  /** the first account of a new server, which becomes its admin. */
  adminSignUp: (email: string, password: string, name: string) =>
    api<User>("POST", "/auth/admin-sign-up", { email, password, name }),
};

export const onboarding = {
  /** marks the signed in user as onboarded. */
  finishUser: () => api<{ isOnboarded: boolean }>("PUT", "/users/me/onboarding", { isOnboarded: true }),
  /** marks the server as set up, admins only. */
  finishServer: () => api<void>("POST", "/system-metadata/admin-onboarding", { isOnboarded: true }),
};

/** where a sign in goes next, gallery's `Route.continue`: only paths on this site. */
export const continueUrl = (value: string | null | undefined, fallback = "/photos") =>
  value && value.startsWith("/") && !value.startsWith("//") ? value : fallback;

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
