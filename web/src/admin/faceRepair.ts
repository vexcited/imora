// gallery's admin face cleanup, `/admin/face-repair`.

import { api } from "../api";

export type ScanOwner = {
  ownerPersonId: string;
  ownerName: string | null;
  thumbnailFaceId: string | null;
  count: number;
  ownerFaceCount: number;
  ownerMissing: boolean;
};

export type ScanPerson = {
  personId: string;
  ownerId: string;
  personName: string | null;
  faceCount: number;
  thumbnailFaceId: string | null;
  eligible: number;
  flagged: number;
  flaggedFraction: number;
  suspectedOwners: ScanOwner[];
  recommendation: "confident" | "review-first";
  reviewReasons: string[];
};

export type Scan = {
  id: string;
  status: "pending" | "running" | "completed" | "failed";
  progress: { scanned: number; total: number } | null;
  totals: {
    eligibleFaces: number;
    flaggedFaces: number;
    affectedPersons: number;
    reviewOnlyByReason: { overCap: number; badTarget: number; unAttributable: number };
  } | null;
  persons: ScanPerson[];
  error: string | null;
  createdAt: string;
  finishedAt: string | null;
};

export type ScanParams = Partial<{ maxDistance: number; minFaces: number; maxFlaggedFraction: number }>;

export type Face = {
  assetFaceId: string;
  localDateTime: string;
  boundingBoxX1: number;
  boundingBoxY1: number;
  boundingBoxX2: number;
  boundingBoxY2: number;
  imageWidth: number;
  imageHeight: number;
};

export type FlaggedFace = Face & { suspectedOwnerId: string };

export type Resolve = {
  personId: string;
  moveToPerson?: { destinationPersonId: string; faceIds: string[]; lock?: boolean }[];
  stay?: string[];
  lock?: string[];
  detach?: string[];
  unknown?: string[];
  entireCluster?: { destinationPersonId: string };
};

export type ResolveResult = {
  moved: number;
  declined: number;
  locked: number;
  detached: number;
  unknown: number;
  skipped: number;
};

export type OwnerPerson = { id: string; name: string; faceCount: number; thumbnailFaceId: string | null };

export type Resolution = {
  id: string;
  assetFaceId: string;
  status: string;
  source: string;
  createdAt: string;
  personId: string | null;
  personName: string | null;
  personThumbnailFaceId: string | null;
  spaceName: string | null;
  actorName: string | null;
};

export type Decline = {
  id: string;
  personId: string | null;
  personName: string | null;
  personThumbnailFaceId: string | null;
  createdAt: string;
};

const base = "/admin/face-repair";

export const faceRepair = {
  latest: () => api<Scan | undefined>("GET", `${base}/scan/latest`),
  defaults: () =>
    api<{ maxDistance: number; minFaces: number; maxFlaggedFraction: number }>("GET", `${base}/scan/defaults`),
  scan: (params?: ScanParams) => api<{ scanId: string }>("POST", `${base}/scan`, params ? { params } : {}),
  flagged: (personId: string) =>
    api<{ personId: string; flaggedFaces: FlaggedFace[] }>("GET", `${base}/scan/person/${personId}`),
  cluster: (personId: string, page: number, size: number, excludeFaceIds: string[] = []) =>
    api<{ faces: Face[]; total: number; hasMore: boolean }>("POST", `${base}/scan/person/${personId}/cluster-faces`, {
      page,
      size,
      excludeFaceIds,
    }),
  person: (personId: string) =>
    api<{ id: string; name: string; ownerId: string; faceCount: number; thumbnailFaceId: string | null }>(
      "GET",
      `${base}/person/${personId}`,
    ),
  resolve: (request: Resolve) => api<ResolveResult>("POST", `${base}/resolve`, request),
  dismiss: (personId: string, suspectedOwnerIds: string[]) =>
    api<{ created: number }>("POST", `${base}/decline`, { persons: [{ personId, suspectedOwnerIds }] }),
  declines: () => api<{ declines: Decline[] }>("GET", `${base}/decline`),
  removeDeclines: (ids: string[]) => api<{ removed: number }>("DELETE", `${base}/decline`, { ids }),
  resolutions: (page: number, size = 50) =>
    api<{ total: number; resolutions: Resolution[] }>("GET", `${base}/resolutions?page=${page}&size=${size}`),
  undo: (verdictIds: string[]) => api<{ removed: number }>("POST", `${base}/resolutions/remove`, { verdictIds }),
  ownerPeople: (ownerId: string, query: string, page: number) =>
    api<{ people: OwnerPerson[]; total: number; hasMore: boolean }>(
      "GET",
      `${base}/owner/${ownerId}/people?page=${page}${query ? `&query=${encodeURIComponent(query)}` : ""}`,
    ),
  createPerson: (ownerId: string, name: string) =>
    api<{ id: string }>("POST", `${base}/owner/${ownerId}/people`, { name }),
};

export const faceThumbnail = (faceId: string) => `/api${base}/faces/${faceId}/thumbnail`;
export const facePreview = (faceId: string) => `/api${base}/faces/${faceId}/preview`;
