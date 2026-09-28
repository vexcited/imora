// the album and activity endpoints.

import { api } from "../api";

export type AlbumRole = "owner" | "editor" | "viewer";

export type UserSummary = {
  id: string;
  email: string;
  name: string;
  profileImagePath: string;
  avatarColor: string;
  profileChangedAt: string;
};

export type AlbumUser = { user: UserSummary; role: AlbumRole };

export type Album = {
  id: string;
  albumName: string;
  description: string;
  albumThumbnailAssetId: string | null;
  createdAt: string;
  updatedAt: string;
  albumUsers: AlbumUser[];
  shared: boolean;
  hasSharedLink: boolean;
  startDate?: string;
  endDate?: string;
  assetCount: number;
  isActivityEnabled: boolean;
  order: "asc" | "desc";
};

export type BulkIdResult = { id: string; success: boolean; error?: string };

export type Activity = {
  id: string;
  assetId: string | null;
  createdAt: string;
  comment?: string | null;
  type: "comment" | "like";
  user: UserSummary;
};

export const albums = {
  list: (filter: { isOwned?: boolean; isShared?: boolean; assetId?: string } = {}) => {
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(filter)) if (value !== undefined) params.set(key, String(value));
    return api<Album[]>("GET", `/albums${params.size ? `?${params}` : ""}`);
  },
  get: (id: string) => api<Album>("GET", `/albums/${id}`),
  create: (albumName: string, assetIds?: string[]) => api<Album>("POST", "/albums", { albumName, assetIds }),
  update: (
    id: string,
    changes: Partial<
      Pick<Album, "albumName" | "description" | "albumThumbnailAssetId" | "isActivityEnabled" | "order">
    >,
  ) => api<Album>("PATCH", `/albums/${id}`, changes),
  remove: (id: string) => api<void>("DELETE", `/albums/${id}`),
  addAssets: (id: string, ids: string[]) => api<BulkIdResult[]>("PUT", `/albums/${id}/assets`, { ids }),
  removeAssets: (id: string, ids: string[]) => api<BulkIdResult[]>("DELETE", `/albums/${id}/assets`, { ids }),
  addUsers: (id: string, albumUsers: { userId: string; role: AlbumRole }[]) =>
    api<Album>("PUT", `/albums/${id}/users`, { albumUsers }),
  updateUser: (id: string, userId: string, role: AlbumRole) =>
    api<void>("PUT", `/albums/${id}/user/${userId}`, { role }),
  removeUser: (id: string, userId: string) => api<void>("DELETE", `/albums/${id}/user/${userId}`),
};

export const activities = {
  list: (albumId: string) => api<Activity[]>("GET", `/activities?albumId=${albumId}`),
  comment: (albumId: string, comment: string) =>
    api<Activity>("POST", "/activities", { albumId, type: "comment", comment }),
  like: (albumId: string) => api<Activity>("POST", "/activities", { albumId, type: "like" }),
  remove: (id: string) => api<void>("DELETE", `/activities/${id}`),
};

export const listUsers = () => api<UserSummary[]>("GET", "/users");

export const coverUrl = (album: Album) =>
  album.albumThumbnailAssetId
    ? `/api/assets/${album.albumThumbnailAssetId}/thumbnail?size=preview&edited=true`
    : undefined;

const dayFormat = new Intl.DateTimeFormat(undefined, {
  month: "short",
  day: "numeric",
  year: "numeric",
  timeZone: "UTC",
});

/** "Jun 1 – Jul 5, 2024" style range of an album, or nothing for an empty album. */
export function albumDates(album: Album) {
  if (!album.startDate || !album.endDate) return "";
  const start = new Date(album.startDate);
  const end = new Date(album.endDate);
  return start.getTime() === end.getTime() ? dayFormat.format(start) : dayFormat.formatRange(start, end);
}
