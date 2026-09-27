import { api } from "../api";

export type NotificationLevel = "success" | "error" | "warning" | "info";
export type NotificationType =
  "JobFailed" | "BackupFailed" | "SystemMessage" | "AlbumInvite" | "AlbumUpdate" | "ClusterGroupRequest" | "Custom";

export type Notification = {
  id: string;
  createdAt: string;
  level: NotificationLevel;
  type: NotificationType;
  title: string;
  description?: string;
  // gallery's album notifications store their data as a json string.
  data?: Record<string, unknown> | string;
  readAt?: string;
};

export type SmtpSettings = {
  enabled: boolean;
  from: string;
  replyTo: string;
  transport: { host: string; port: number; username: string; password: string; ignoreCert: boolean; secure: boolean };
};

/** the data of a notification, parsed when gallery stored it as text. */
export function dataOf(notification: Notification): Record<string, unknown> {
  const { data } = notification;
  if (typeof data !== "string") return data ?? {};
  try {
    return JSON.parse(data);
  } catch {
    return {};
  }
}

export const notifications = {
  unread: () => api<Notification[]>("GET", "/notifications?unread=true"),
  markRead: (id: string) => api<Notification>("PUT", `/notifications/${id}`, { readAt: new Date().toISOString() }),
  markAllRead: (ids: string[]) => api<void>("PUT", "/notifications", { ids, readAt: new Date().toISOString() }),
};

export const notificationAdmin = {
  testEmail: (smtp: SmtpSettings) => api<{ messageId: string }>("POST", "/admin/notifications/test-email", smtp),
  preview: (name: "welcome" | "album-invite" | "album-update", template: string) =>
    api<{ name: string; html: string }>("POST", `/admin/notifications/templates/${name}`, { template }),
};
