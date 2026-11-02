// the people, faces and face suggestion endpoints.

import { createSignal } from "solid-js";

import type { UserSummary } from "../albums/api";
import { api } from "../api";
import { on } from "../realtime";

/** read sees the person, write can also rename it and set its birth date, admin can also delete and merge it. */
export type PersonRole = "read" | "write" | "admin";

export type PersonShareUser = UserSummary & { role: PersonRole };

/** another owner's row of the same person, shared with the viewer. */
export type OtherPerson = { sharedById: string; name: string; birthDate: string | null; role: PersonRole };

export type Person = {
  id: string;
  name: string;
  birthDate: string | null;
  thumbnailPath: string;
  isHidden: boolean;
  isFavorite?: boolean;
  color?: string;
  updatedAt?: string;
  filterId?: string;
  numberOfAssets?: number;
  type: string;
  species: string | null;
  otherPeople?: OtherPerson[];
  /** who shared this person with the viewer. */
  sharedBy?: PersonShareUser[];
  /** who the viewer shared this person with. */
  sharedWith?: PersonShareUser[];
};

export type PeoplePage = { total: number; hidden: number; hasNextPage?: boolean; people: Person[] };

export type PersonChanges = Partial<{
  name: string;
  birthDate: string | null;
  isHidden: boolean;
  isFavorite: boolean;
  color: string | null;
  featureFaceAssetId: string;
  /** restricts a change to this user's row, only name and birth date for another user. */
  userId: string;
}>;

export type PeopleFilter = { sharedById?: string; sharedWithId?: string; isFavorite?: boolean };

export type UpdateStrategy = "everyone" | "self";

export type FaceBox = {
  id: string;
  imageWidth: number;
  imageHeight: number;
  boundingBoxX1: number;
  boundingBoxX2: number;
  boundingBoxY1: number;
  boundingBoxY2: number;
};

export type AssetFace = FaceBox & { sourceType?: string; person: Person | null };
export type PersonFace = FaceBox & { assetId: string; isRepresentative: boolean; fileCreatedAt?: string };
export type Suggestion = FaceBox & { assetFaceId: string; assetId: string; distance: number; fileCreatedAt?: string };

const query = (params: Record<string, string | number | boolean | undefined>) => {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) if (value !== undefined) search.set(key, String(value));
  return search.size ? `?${search}` : "";
};

export const people = {
  list: (
    options: PeopleFilter & {
      withHidden?: boolean;
      isHidden?: boolean;
      name?: string;
      type?: "person" | "pet";
      page?: number;
      size?: number;
    } = {},
  ) => api<PeoplePage>("GET", `/people${query({ withSharedSpaces: true, ...options })}`),
  /** the owner's own people, ordered by how close their face is to `closestAssetId` when given. */
  own: (options: { withHidden?: boolean; closestAssetId?: string; size?: number } = {}) =>
    api<PeoplePage>("GET", `/people${query(options)}`),
  search: (name: string, withHidden = false) =>
    api<Person[]>("GET", `/search/person${query({ name, withHidden, withSharedSpaces: true })}`),
  get: (id: string) => api<Person>("GET", `/people/${id}`),
  statistics: (id: string) => api<{ assets: number; faces: number }>("GET", `/people/${id}/statistics`),
  create: (changes: PersonChanges = {}) => api<Person>("POST", "/people", changes),
  update: (id: string, changes: PersonChanges) => api<Person>("PUT", `/people/${id}`, changes),
  updateAll: (people: (PersonChanges & { id: string })[]) =>
    api<{ id: string; success: boolean; error?: string }[]>("PUT", "/people", { people }),
  /** deletes the viewer's rows, or `userId`'s, other owners keep their copies. */
  remove: (ids: string[], userId?: string) => api<void>("DELETE", "/people", { ids, userId }),
  merge: (ids: string[]) => api<{ id: string; success: boolean; error?: string }[]>("POST", "/people/merge", { ids }),
  faces: (id: string, page = 1, size = 50) =>
    api<{ faces: PersonFace[]; hasNextPage: boolean }>("GET", `/people/${id}/faces${query({ page, size })}`),
  setRepresentative: (id: string, assetFaceId: string) =>
    api<Person>("PUT", `/people/${id}/representative-face`, { assetFaceId }),
  /** moves the faces of `personId` on each asset onto `id`. */
  reassign: (id: string, data: { personId: string; assetId: string }[]) =>
    api<Person[]>("PUT", `/people/${id}/reassign`, { data }),
  suggestions: (id: string, page = 1, size = 20) =>
    api<{ total: number; items: Suggestion[] }>("GET", `/people/${id}/face-suggestions${query({ page, size })}`),
  resolve: (id: string, faceId: string, action: "confirm" | "reject" | "ignore") =>
    api<{ acted: boolean }>("POST", `/people/${id}/face-suggestions/${faceId}/${action}`),
};

export const faces = {
  forAsset: (assetId: string) => api<AssetFace[]>("GET", `/faces${query({ id: assetId })}`),
  create: (face: {
    personId: string;
    assetId: string;
    imageWidth: number;
    imageHeight: number;
    x: number;
    y: number;
    width: number;
    height: number;
  }) => api<void>("POST", "/faces", face),
  /** puts the face on the person `personId`. */
  reassign: (faceId: string, personId: string) => api<Person>("PUT", `/faces/${personId}`, { id: faceId }),
  remove: (faceId: string) => api<void>("DELETE", `/faces/${faceId}`, { force: false }),
};

// gallery bumps `updatedAt` when a new portrait is ready, which changes the url.
const [portraits, setPortraits] = createSignal(new Map<string, string>());
on("on_person_thumbnail", (id) => setPortraits((map) => new Map(map).set(id, new Date().toISOString())));

export const personThumbnail = (person: Pick<Person, "id" | "updatedAt">) => {
  const updatedAt = portraits().get(person.id) ?? person.updatedAt;
  return `/api/people/${person.id}/thumbnail${updatedAt ? `?updatedAt=${encodeURIComponent(updatedAt)}` : ""}`;
};

export const faceThumbnail = (personId: string, faceId: string) => `/api/people/${personId}/faces/${faceId}/thumbnail`;

/** upstream's `withUpdateStrategy`: with `self`, name and birth date edits only change the viewer's own row. */
export const withUpdateStrategy = (changes: PersonChanges, strategy: UpdateStrategy | undefined, userId: string) =>
  strategy === "self" && ("name" in changes || "birthDate" in changes) ? { ...changes, userId } : changes;

/** "Carol", or the placeholder an unnamed person gets. */
export const displayName = (person: Pick<Person, "name">) => person.name || "Unnamed";

/** years old today, from a `YYYY-MM-DD` birth date. */
export function age(birthDate: string) {
  const [year, month, day] = birthDate.split("-").map(Number);
  const now = new Date();
  let years = now.getFullYear() - year;
  if (now.getMonth() + 1 < month || (now.getMonth() + 1 === month && now.getDate() < day)) years--;
  return years;
}
