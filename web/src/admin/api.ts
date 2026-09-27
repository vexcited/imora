// the admin endpoints: users and the system configuration.

import { api, type Session, type User } from "../api";
import type { AssetStatistics, AvatarColor } from "../settings/api";

export type UserCreate = {
  email: string;
  password: string;
  name: string;
  storageLabel?: string | null;
  quotaSizeInBytes?: number | null;
  shouldChangePassword?: boolean;
  isAdmin?: boolean;
};

export type UserUpdate = Partial<{
  email: string;
  password: string;
  name: string;
  avatarColor: AvatarColor | null;
  storageLabel: string | null;
  quotaSizeInBytes: number | null;
  shouldChangePassword: boolean;
  isAdmin: boolean;
  pinCode: null;
}>;

export const adminUsers = {
  list: (withDeleted = true) => api<User[]>("GET", `/admin/users?withDeleted=${withDeleted}`),
  create: (user: UserCreate) => api<User>("POST", "/admin/users", user),
  update: (id: string, changes: UserUpdate) => api<User>("PUT", `/admin/users/${id}`, changes),
  remove: (id: string, force = false) => api<User>("DELETE", `/admin/users/${id}`, { force }),
  restore: (id: string) => api<User>("POST", `/admin/users/${id}/restore`),
  sessions: (id: string) => api<Session[]>("GET", `/admin/users/${id}/sessions`),
  statistics: (id: string) => api<AssetStatistics>("GET", `/admin/users/${id}/statistics`),
};

/** the whole config, only the sections imora uses are edited, the rest is sent back as it came. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type SystemConfig = Record<string, any>;

export const systemConfig = {
  get: () => api<SystemConfig>("GET", "/system-config"),
  defaults: () => api<SystemConfig>("GET", "/system-config/defaults"),
  save: (config: SystemConfig) => api<SystemConfig>("PUT", "/system-config", config),
};
