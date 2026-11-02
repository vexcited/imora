// the account endpoints behind user settings: profile, preferences, security and api keys.

import { api, ApiError, type User } from "../api";

export const AVATAR_COLORS = [
  "primary",
  "pink",
  "red",
  "yellow",
  "blue",
  "green",
  "purple",
  "orange",
  "gray",
  "amber",
] as const;
export type AvatarColor = (typeof AVATAR_COLORS)[number];

export const MEMORY_TYPES: { key: string; label: string; description: string }[] = [
  { key: "on_this_day", label: "On this day", description: "Photos taken on this date in previous years." },
  { key: "birthday", label: "Birthdays", description: "Memories on the birthdays of people you named." },
  { key: "recent_trip", label: "Recent trips", description: "Places you recently visited away from home." },
  { key: "month_recap", label: "This month", description: "Photos from this calendar month in previous years." },
  {
    key: "favorites_throwback",
    label: "Favorite moments",
    description: "Your favorites from this month in past years.",
  },
  { key: "on_this_day_place", label: "On this day, in a place", description: "This date across years, in one place." },
  { key: "season_recap", label: "Season recap", description: "A look back at a past season when a new one begins." },
  { key: "people_together", label: "People together", description: "Two people often photographed together." },
  { key: "video_moments", label: "Video moments", description: "Videos filmed in this month of a past year." },
  {
    key: "trip_anniversary",
    label: "Trip anniversaries",
    description: "Past trips on the anniversary of their first day.",
  },
  { key: "themed", label: "Themes", description: "Themes like sunsets, food or beach days." },
  {
    key: "person_throwback",
    label: "Times with someone",
    description: "Someone you have not photographed in a while.",
  },
];

export type Preferences = {
  albums: { defaultAssetOrder: "asc" | "desc" };
  memories: { enabled: boolean; duration: number; sidebarWeb: boolean; types: Record<string, boolean> };
  people: {
    enabled: boolean;
    sidebarWeb: boolean;
    minimumFaces?: number;
    /** who a name or birth date change reaches, `self` only changes the user's own copy. */
    updateStrategy?: "everyone" | "self";
  };
  sharedLinks: { enabled: boolean; sidebarWeb: boolean };
  download: { archiveSize: number; includeEmbeddedVideos: boolean };
  recentlyAdded: { sidebarWeb: boolean };
  emailNotifications: { enabled: boolean; albumInvite: boolean; albumUpdate: boolean };
};

/** gallery's defaults, used when the preferences cannot be read. */
export const DEFAULT_PREFERENCES: Preferences = {
  albums: { defaultAssetOrder: "desc" },
  memories: { enabled: true, duration: 5, sidebarWeb: true, types: {} },
  people: { enabled: true, sidebarWeb: false, minimumFaces: 3, updateStrategy: "everyone" },
  sharedLinks: { enabled: true, sidebarWeb: false },
  download: { archiveSize: 4 * 1024 ** 3, includeEmbeddedVideos: false },
  recentlyAdded: { sidebarWeb: false },
  emailNotifications: { enabled: true, albumInvite: true, albumUpdate: true },
};

export type PreferencesUpdate = { [K in keyof Preferences]?: Partial<Preferences[K]> };

export type ApiKey = { id: string; name: string; createdAt: string; updatedAt: string; permissions: string[] };

export type AuthStatus = { pinCode: boolean; password: boolean; isElevated: boolean };

export type AssetStatistics = { images: number; videos: number; total: number };

/** what gallery's `/config` shows any user of the server settings. */
export type UserConfig = { oauth?: { accountManagementUrl?: string }; passkey?: { enabled: boolean } };

export const account = {
  config: () => api<UserConfig>("GET", "/config"),
  update: (changes: { name?: string; email?: string; avatarColor?: AvatarColor | null }) =>
    api<User>("PUT", "/users/me", changes),
  preferences: () => api<Preferences>("GET", "/users/me/preferences"),
  updatePreferences: (changes: PreferencesUpdate) => api<Preferences>("PUT", "/users/me/preferences", changes),
  statistics: () => api<AssetStatistics>("GET", "/assets/statistics"),
  changePassword: (password: string, newPassword: string, invalidateSessions: boolean) =>
    api<User>("POST", "/auth/change-password", { password, newPassword, invalidateSessions }),
  status: () => api<AuthStatus>("GET", "/auth/status"),
  setupPin: (pinCode: string) => api<void>("POST", "/auth/pin-code", { pinCode }),
  changePin: (proof: { pinCode?: string; password?: string }, newPinCode: string) =>
    api<void>("PUT", "/auth/pin-code", { ...proof, newPinCode }),
  unlock: (pinCode: string) => api<void>("POST", "/auth/session/unlock", { pinCode }),
  lock: () => api<void>("POST", "/auth/session/lock"),
  resetPin: (proof: { pinCode?: string; password?: string }) => api<void>("DELETE", "/auth/pin-code", proof),
  uploadPicture: async (file: File) => {
    const form = new FormData();
    form.append("file", file);
    const response = await fetch("/api/users/profile-image", {
      method: "POST",
      credentials: "same-origin",
      body: form,
    });
    const data = await response.json().catch(() => undefined);
    if (!response.ok) throw new ApiError(response.status, data?.message ?? response.statusText);
  },
  removePicture: () => api<void>("DELETE", "/users/profile-image"),
};

/** the extensions gallery accepts for profile pictures. */
export const PROFILE_EXTENSIONS = [".avif", ".jpeg", ".jpg", ".png", ".webp", ".dng", ".heic", ".heif", ".svg"];

export const apiKeys = {
  list: () => api<ApiKey[]>("GET", "/api-keys"),
  create: (name: string) =>
    api<{ secret: string; apiKey: ApiKey }>("POST", "/api-keys", { name, permissions: ["all"] }),
  rename: (id: string, name: string) => api<ApiKey>("PUT", `/api-keys/${id}`, { name }),
  remove: (id: string) => api<void>("DELETE", `/api-keys/${id}`),
};

export function formatSize(bytes: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value.toFixed(value >= 10 || unit === 0 ? 0 : 1)} ${units[unit]}`;
}
