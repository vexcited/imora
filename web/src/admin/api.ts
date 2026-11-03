// the admin endpoints: users, job queues, server statistics, storage migration and the system configuration.

import { api, type Session, type User } from "../api";
import type { AssetStatistics, AvatarColor, Preferences } from "../settings/api";

export type UserCreate = {
  email: string;
  password: string;
  name: string;
  storageLabel?: string | null;
  quotaSizeInBytes?: number | null;
  shouldChangePassword?: boolean;
  isAdmin?: boolean;
  notify?: boolean;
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
  get: (id: string) => api<User>("GET", `/admin/users/${id}`),
  create: (user: UserCreate) => api<User>("POST", "/admin/users", user),
  update: (id: string, changes: UserUpdate) => api<User>("PUT", `/admin/users/${id}`, changes),
  remove: (id: string, force = false) => api<User>("DELETE", `/admin/users/${id}`, { force }),
  restore: (id: string) => api<User>("POST", `/admin/users/${id}/restore`),
  sessions: (id: string) => api<Session[]>("GET", `/admin/users/${id}/sessions`),
  statistics: (id: string) => api<AssetStatistics>("GET", `/admin/users/${id}/statistics`),
  preferences: (id: string) => api<Preferences>("GET", `/admin/users/${id}/preferences`),
  heatmap: (id: string, range: HeatmapRange) =>
    api<CalendarHeatmap>("GET", `/admin/users/${id}/calendar-heatmap?from=${range.from}&to=${range.to}&type=Upload`),
};

export type CalendarHeatmap = {
  from: string;
  to: string;
  series: { date: string; count: number }[];
  totalCount: number;
};

export type HeatmapRange = { from: string; to: string };

/** gallery's `getHeatmapRange`: 52 weeks up to today in utc, starting on a sunday. */
export function heatmapRange(): HeatmapRange {
  const day = 86_400_000;
  const now = new Date();
  const to = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
  const from = to - 51 * 7 * day + day;
  const sunday = from - new Date(from).getUTCDay() * day;
  const iso = (ms: number) => new Date(ms).toISOString().slice(0, 10);
  return { from: iso(sunday), to: iso(to) };
}

export type QueueName =
  | "thumbnailGeneration"
  | "metadataExtraction"
  | "videoConversion"
  | "faceDetection"
  | "facialRecognition"
  | "smartSearch"
  | "duplicateDetection"
  | "backgroundTask"
  | "storageTemplateMigration"
  | "migration"
  | "search"
  | "sidecar"
  | "library"
  | "notifications"
  | "backupDatabase"
  | "ocr"
  | "workflow"
  | "editor"
  | "integrityCheck"
  | "peopleBackfill"
  | "petDetection"
  | "petRecognition"
  | "storageBackendMigration"
  | "classification"
  | "qualityAnalysis"
  | "spatialScene";

export type QueueStatistics = {
  active: number;
  completed: number;
  failed: number;
  delayed: number;
  waiting: number;
  paused: number;
};

export type Queue = {
  name: QueueName;
  isPaused: boolean;
  statistics: QueueStatistics;
  jobTypes?: { name: string; active: number; waiting: number; delayed: number; paused: number }[];
};

export type QueueCommand = "start" | "pause" | "resume" | "empty" | "clear-failed";

export const queues = {
  list: () => api<Queue[]>("GET", "/queues"),
  get: (name: QueueName) => api<Queue>("GET", `/queues/${name}`),
  update: (name: QueueName, isPaused: boolean) => api<Queue>("PUT", `/queues/${name}`, { isPaused }),
  empty: (name: QueueName, failed: boolean) => api<void>("DELETE", `/queues/${name}/jobs`, { failed }),
  command: (name: QueueName, command: QueueCommand, force?: boolean) =>
    api<unknown>("PUT", `/jobs/${name}`, force === undefined ? { command } : { command, force }),
  create: (name: string) => api<void>("POST", "/jobs", { name }),
};

export type ServerStatistics = {
  photos: number;
  videos: number;
  usage: number;
  usagePhotos: number;
  usageVideos: number;
  usageByUser: {
    userId: string;
    userName: string;
    photos: number;
    videos: number;
    usage: number;
    usagePhotos: number;
    usageVideos: number;
    quotaSizeInBytes: number | null;
  }[];
};

export const serverStatistics = () => api<ServerStatistics>("GET", "/server/statistics");

export type MigrationDirection = "toS3" | "toDisk";
export type MigrationFileType =
  | "originals"
  | "thumbnails"
  | "previews"
  | "fullsize"
  | "encodedVideos"
  | "sidecars"
  | "personThumbnails"
  | "profileImages";

export type MigrationEstimate = {
  direction: MigrationDirection;
  fileCounts: Record<MigrationFileType | "total", number>;
  estimatedSizeBytes: number;
};

export type MigrationStatus = QueueStatistics & { isActive: boolean };

export const storageMigration = {
  estimate: (direction: MigrationDirection) =>
    api<MigrationEstimate>("GET", `/storage-migration/estimate?direction=${direction}`),
  status: () => api<MigrationStatus>("GET", "/storage-migration/status"),
  start: (body: {
    direction: MigrationDirection;
    deleteSource: boolean;
    concurrency: number;
    fileTypes: Record<MigrationFileType, boolean>;
  }) => api<{ batchId: string }>("POST", "/storage-migration/start", body),
  rollback: (batchId: string) =>
    api<{ rolledBack: number; failed: number; total: number }>("POST", `/storage-migration/rollback/${batchId}`),
};

/** the whole config, only the sections imora uses are edited, the rest is sent back as it came. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type SystemConfig = Record<string, any>;

export const systemConfig = {
  get: () => api<SystemConfig>("GET", "/admin/config"),
  defaults: () => api<SystemConfig>("GET", "/admin/config/defaults"),
  save: (config: SystemConfig) => api<SystemConfig>("PUT", "/admin/config", config),
  /** clears every user's oauth link, before moving to another provider. */
  unlinkAllOAuth: () => api<void>("POST", "/admin/auth/unlink-all"),
};

/** what a machine learning server is doing right now, `limit` 0 for a plain url without one. */
export type MlJobStatus = { task: string; inFlight: number; served: number; averageMs: number };

export type MlServerStatus = {
  name: string;
  url: string;
  healthy: boolean;
  inFlight: number;
  limit: number;
  averageMs: number;
  served: number;
  failed: number;
  jobs: MlJobStatus[];
};

export const machineLearningServers = () => api<MlServerStatus[]>("GET", "/system-config/machine-learning-servers");

export const classification = {
  /** gallery's "scan all libraries": classifies every photo again. */
  scan: () => api<void>("POST", "/classification/scan"),
};

export type IntegrityType = "untracked_file" | "missing_file" | "checksum_mismatch";
export type IntegrityItem = { id: string; type: IntegrityType; path: string };
export type IntegrityPage = { items: IntegrityItem[]; nextCursor?: string };

export const integrity = {
  summary: () => api<Record<IntegrityType, number>>("GET", "/admin/integrity/summary"),
  report: (type: IntegrityType, cursor?: string) =>
    api<IntegrityPage>("GET", `/admin/integrity/report?${new URLSearchParams(cursor ? { type, cursor } : { type })}`),
  remove: (id: string) => api<void>("DELETE", `/admin/integrity/report/${id}`),
  fileUrl: (id: string) => `/api/admin/integrity/report/${id}/file`,
  csvUrl: (type: IntegrityType) => `/api/admin/integrity/report/${type}/csv`,
};

export type MaintenanceAction = "start" | "end" | "select_database_restore" | "restore_database";
export type MaintenanceStatus = {
  active: boolean;
  action: MaintenanceAction;
  progress?: number;
  task?: string;
  error?: string;
};

export const maintenance = {
  set: (action: MaintenanceAction) => api<void>("POST", "/admin/maintenance", { action }),
  status: () => api<MaintenanceStatus>("GET", "/admin/maintenance/status"),
  login: (token?: string) => api<{ username: string }>("POST", "/admin/maintenance/login", token ? { token } : {}),
};
