// the endpoints behind the asset viewer.

import { api, ApiError } from "../api";
import type { UserSummary } from "../albums/api";
import { personThumbnail } from "../people/api";
import type { ShareAuth } from "../sharing/api";

export type Exif = {
  modifyDate?: string | null;
  make: string | null;
  model: string | null;
  exifImageWidth: number | null;
  exifImageHeight: number | null;
  fileSizeInByte: number | null;
  orientation: string | null;
  dateTimeOriginal: string | null;
  timeZone: string | null;
  lensModel: string | null;
  fNumber: number | null;
  focalLength: number | null;
  iso: number | null;
  exposureTime: string | null;
  latitude: number | null;
  longitude: number | null;
  city: string | null;
  state: string | null;
  country: string | null;
  description: string | null;
  projectionType: string | null;
  rating: number | null;
};

export type Person = {
  id: string;
  name: string;
  birthDate: string | null;
  thumbnailPath: string;
  isHidden: boolean;
  updatedAt?: string;
};

export type Tag = { id: string; name: string; value: string; color?: string };

export type Asset = {
  id: string;
  type: "IMAGE" | "VIDEO" | "AUDIO" | "OTHER";
  ownerId?: string;
  owner?: UserSummary;
  originalFileName?: string;
  originalMimeType?: string;
  thumbhash: string | null;
  fileCreatedAt?: string;
  fileModifiedAt?: string;
  originalPath?: string;
  localDateTime: string;
  createdAt?: string;
  isFavorite?: boolean;
  isArchived?: boolean;
  isTrashed?: boolean;
  visibility?: "archive" | "timeline" | "hidden" | "locked";
  duration: string | number | null;
  exifInfo?: Exif;
  livePhotoVideoId?: string | null;
  tags?: Tag[];
  people?: Person[];
  stack?: { id: string; primaryAssetId: string; assetCount: number } | null;
  hasMetadata: boolean;
  width: number | null;
  height: number | null;
  /** the server offers the spatial scene, only on single asset reads. */
  spatialScene?: boolean;
};

export type OcrBox = {
  id: string;
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  x3: number;
  y3: number;
  x4: number;
  y4: number;
  text: string;
};

export type AssetChanges = Partial<{
  isFavorite: boolean;
  visibility: "archive" | "timeline" | "locked";
  description: string;
  rating: number | null;
  dateTimeOriginal: string;
  latitude: number;
  longitude: number;
}>;

const query = (share?: ShareAuth, extra: Record<string, string> = {}) => {
  const params = new URLSearchParams({ ...share, ...extra });
  return params.size ? `?${params}` : "";
};

export const assets = {
  get: (id: string, share?: ShareAuth) => api<Asset>("GET", `/assets/${id}${query(share)}`),
  update: (id: string, changes: AssetChanges) => api<Asset>("PUT", `/assets/${id}`, changes),
  /** the caller's own favorites, any photo they can see. */
  favorite: (ids: string[], isFavorite: boolean) => api<void>("PUT", "/assets/favorites", { ids, isFavorite }),
  trash: (ids: string[]) => api<void>("DELETE", "/assets", { ids }),
  /** skips the trash, gallery deletes locked photos this way. */
  remove: (ids: string[]) => api<void>("DELETE", "/assets", { ids, force: true }),
  setVisibility: (ids: string[], visibility: "archive" | "timeline" | "locked") =>
    api<void>("PUT", "/assets", { ids, visibility }),
  restore: (ids: string[]) => api<{ count: number }>("POST", "/trash/restore/assets", { ids }),
  restoreAll: () => api<{ count: number }>("POST", "/trash/restore"),
  emptyTrash: () => api<{ count: number }>("POST", "/trash/empty"),
  ocr: (id: string, share?: ShareAuth) => api<OcrBox[]>("GET", `/assets/${id}/ocr${query(share)}`),
  stack: (id: string) => api<Stack>("GET", `/stacks/${id}`),
};

export type Stack = { id: string; primaryAssetId: string; assets: Asset[] };

/** `/stacks`, the first id of a new stack becomes its primary asset. */
export const stacks = {
  create: (assetIds: string[]) => api<Stack>("POST", "/stacks", { assetIds }),
  get: (id: string) => api<Stack>("GET", `/stacks/${id}`),
  setPrimary: (id: string, primaryAssetId: string) => api<Stack>("PUT", `/stacks/${id}`, { primaryAssetId }),
  removeAsset: (id: string, assetId: string) => api<void>("DELETE", `/stacks/${id}/assets/${assetId}`),
  remove: (ids: string[]) => api<void>("DELETE", "/stacks", { ids }),
};

export type Edit =
  | { action: "crop"; parameters: { x: number; y: number; width: number; height: number } }
  | { action: "rotate"; parameters: { angle: 0 | 90 | 180 | 270 } }
  | { action: "mirror"; parameters: { axis: "horizontal" | "vertical" } };

export const edits = {
  get: (id: string) => api<{ assetId: string; edits: Edit[] }>("GET", `/assets/${id}/edits`),
  save: (id: string, list: Edit[]) => api<unknown>("PUT", `/assets/${id}/edits`, { edits: list }),
  remove: (id: string) => api<void>("DELETE", `/assets/${id}/edits`),
};

export type Adjust = { exposure: number; contrast: number; saturation: number; invert: boolean };

/** `/assets/:id/adjust`, gallery's colour adjustment kept beside the edits. */
export const adjusts = {
  get: (id: string) => api<Adjust>("GET", `/assets/${id}/adjust`),
  save: (id: string, adjust: Adjust) => api<Adjust>("PUT", `/assets/${id}/adjust`, adjust),
  remove: (id: string) => api<void>("DELETE", `/assets/${id}/adjust`),
};

export type Trim = { startTime: number; endTime: number };

/** `/assets/:id/trim`, the part of the original a video keeps, `null` when it is not trimmed. */
export const trims = {
  get: (id: string) =>
    api<Trim & { originalDuration: number }>("GET", `/assets/${id}/trim`).catch((error: unknown) => {
      if (error instanceof ApiError && error.status === 404) return null;
      throw error;
    }),
  save: (id: string, trim: Trim) => api<unknown>("PUT", `/assets/${id}/trim`, trim),
  remove: (id: string) => api<void>("DELETE", `/assets/${id}/trim`),
};

/** the photo as uploaded, what the editor works from. */
export const originalPreviewUrl = (id: string, cache?: string | null) =>
  `/api/assets/${id}/thumbnail${query(undefined, { size: "preview", edited: "false", ...(cache ? { c: cache } : {}) })}`;

export const mediaUrl = (
  id: string,
  size: "thumbnail" | "preview" | "fullsize",
  share?: ShareAuth,
  cache?: string | null,
) => `/api/assets/${id}/thumbnail${query(share, { size, edited: "true", ...(cache ? { c: cache } : {}) })}`;

/** the greyscale depth map of the spatial scene, brighter is nearer. */
export const depthUrl = (id: string, share?: ShareAuth, cache?: string | null) =>
  `/api/assets/${id}/depth${query(share, cache ? { c: cache } : {})}`;

export const playbackUrl = (id: string, share?: ShareAuth) => `/api/assets/${id}/video/playback${query(share)}`;

/** gallery's real time transcoding: a playlist that starts a streaming session on the server. */
export const hlsUrl = (id: string, share?: ShareAuth) => `/api/assets/${id}/video/stream/main.m3u8${query(share)}`;

export const hlsSessionUrl = (id: string, session: string, share?: ShareAuth) =>
  `/api/assets/${id}/video/stream/${session}${query(share)}`;

/** the share key or slug hls.js adds to every playlist and segment request. */
export const shareParams = (share?: ShareAuth) => new URLSearchParams({ ...share });

export const personThumbnailUrl = (id: string, updatedAt?: string) => personThumbnail({ id, updatedAt });
