// gallery's timeline and map urls carry their filters as plain params (`filter-url.ts`), plus `q` for
// a smart search and `sort`. read here into search terms, so links made for gallery open in imora.

import type { TimelineOptions } from "../timeline/api";
import type { SearchTerms } from "./api";

const FILTER_PARAMS = [
  "people",
  "tags",
  "city",
  "state",
  "country",
  "make",
  "model",
  "lens",
  "description",
  "filename",
  "ocr",
  "type",
  "favorite",
  "album",
  "albumId",
  "owner",
  "rating",
  "from",
  "to",
  "year",
  "month",
] as const;

// `TEXT_FILTER_PARAM_MAX_LENGTH`, counted in code points.
const TEXT_MAX = 200;

export type GalleryParams = {
  terms: SearchTerms;
  /** gallery's owner chip, the timeline takes it but search does not. */
  ownerId?: string;
  /** `?q=`, a smart search on the page. */
  query?: string;
  sort?: "asc" | "desc" | "relevance";
};

/** whether the url holds any of gallery's filter, search or sort params. */
export function hasGalleryParams(params: URLSearchParams) {
  return ["q", "sort", ...FILTER_PARAMS].some((key) => params.has(key));
}

const clamp = (value: string | undefined) =>
  value === undefined || [...value].length <= TEXT_MAX ? value : [...value].slice(0, TEXT_MAX).join("");

const list = (value: string | null) =>
  value
    ?.split(",")
    .map((item) => item.trim())
    .filter(Boolean) ?? [];

function bounded(value: string | null, min: number, max: number) {
  if (!value) return undefined;
  const parsed = Number(value);
  return Number.isSafeInteger(parsed) && parsed >= min && parsed <= max ? parsed : undefined;
}

function dateOnly(value: string | null) {
  const match = value && /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return undefined;
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const date = new Date(Date.UTC(year, month - 1, day));
  const valid = date.getUTCFullYear() === year && date.getUTCMonth() === month - 1 && date.getUTCDate() === day;
  return valid ? date : undefined;
}

/** `decodeFilterParams` and `buildFilterContext`, as search terms. */
export function readGalleryParams(params: URLSearchParams): GalleryParams {
  const get = (key: string) => params.get(key)?.trim() || undefined;
  const terms: SearchTerms = {};

  const people = list(params.get("people"));
  const tags = list(params.get("tags"));
  if (people.length) terms.personIds = people;
  if (tags.length) terms.tagIds = tags;
  terms.city = get("city");
  terms.state = get("state");
  terms.country = get("country");
  terms.make = get("make");
  terms.model = get("model");
  terms.lensModel = get("lens");
  terms.description = clamp(get("description"));
  terms.originalFileName = clamp(get("filename"));
  terms.ocr = clamp(get("ocr"));

  const type = params.get("type");
  if (type === "image" || type === "video") terms.type = type === "image" ? "IMAGE" : "VIDEO";
  const favorite = params.get("favorite");
  if (favorite === "true" || favorite === "false") terms.isFavorite = favorite === "true";

  // an album id wins over the has or none album filter, like the server.
  const albumId = get("albumId");
  if (albumId) terms.albumIds = [albumId];
  else if (params.get("album") === "none") terms.isNotInAlbum = true;
  else if (params.get("album") === "has") terms.isInAlbum = true;

  const rating = bounded(params.get("rating"), 1, 5);
  if (rating !== undefined) terms.rating = rating;

  // from and to win over a year and month.
  const from = dateOnly(params.get("from"));
  const to = dateOnly(params.get("to"));
  if (from || to) {
    if (from) terms.takenAfter = from.toISOString();
    if (to) {
      to.setUTCDate(to.getUTCDate() + 1);
      terms.takenBefore = to.toISOString();
    }
  } else {
    const year = bounded(params.get("year"), 1000, 9999);
    const month = year === undefined ? undefined : bounded(params.get("month"), 1, 12);
    if (year !== undefined) {
      terms.takenAfter = new Date(Date.UTC(year, month ? month - 1 : 0, 1)).toISOString();
      terms.takenBefore = new Date(Date.UTC(month ? year : year + 1, month ?? 0, 1)).toISOString();
    }
  }

  for (const key of Object.keys(terms) as (keyof SearchTerms)[]) {
    if (terms[key] === undefined) delete terms[key];
  }

  const query = get("q");
  const sort = params.get("sort");
  return {
    terms,
    ownerId: get("owner"),
    query,
    // `getSortOrder`: newest first, or by relevance once there is a query.
    sort: sort === "asc" || sort === "desc" ? sort : query ? "relevance" : undefined,
  };
}

const day = (iso: string, shift = 0) => {
  const date = new Date(iso);
  date.setUTCDate(date.getUTCDate() + shift);
  return date.toISOString().slice(0, 10);
};

/** `encodeFilterParams`, the other way, for a filter removed on the page. */
export function writeGalleryParams(filters: GalleryParams): URLSearchParams {
  const { terms, ownerId, query, sort } = filters;
  const params = new URLSearchParams();
  if (query) params.set("q", query);
  if (sort === "asc" || (sort === "desc" && query)) params.set("sort", sort);
  if (terms.personIds?.length) params.set("people", terms.personIds.join(","));
  if (terms.tagIds?.length) params.set("tags", terms.tagIds.join(","));
  const set = (key: string, value: string | undefined) => value && params.set(key, value);
  set("city", terms.city);
  set("state", terms.state);
  set("country", terms.country);
  set("make", terms.make);
  set("model", terms.model);
  set("lens", terms.lensModel);
  set("owner", ownerId);
  set("description", terms.description);
  set("filename", terms.originalFileName);
  set("ocr", terms.ocr);
  if (terms.type) params.set("type", terms.type === "IMAGE" ? "image" : "video");
  if (terms.isFavorite !== undefined) params.set("favorite", String(terms.isFavorite));
  if (terms.albumIds?.length) params.set("albumId", terms.albumIds[0]);
  else if (terms.isNotInAlbum) params.set("album", "none");
  else if (terms.isInAlbum) params.set("album", "has");
  if (terms.rating !== undefined) params.set("rating", String(terms.rating));
  if (terms.takenAfter) params.set("from", day(terms.takenAfter));
  if (terms.takenBefore) params.set("to", day(terms.takenBefore, -1));
  return params;
}

/** `buildPhotosTimelineOptions`: the filters narrow the page's own timeline options. */
export function timelineFilters(base: TimelineOptions, filters: GalleryParams): TimelineOptions {
  const { terms, ownerId, sort } = filters;
  const options: TimelineOptions = { ...base };
  // a favorites filter keeps to the owner's own photos, their favorites are theirs alone.
  if (terms.isFavorite !== undefined) {
    delete options.withPartners;
    delete options.withSharedSpaces;
  }
  const keys = [
    "personIds",
    "tagIds",
    "city",
    "state",
    "country",
    "make",
    "model",
    "lensModel",
    "description",
    "originalFileName",
    "ocr",
    "type",
    "isFavorite",
    "rating",
    "takenAfter",
    "takenBefore",
  ] as const;
  for (const key of keys) {
    const value = terms[key];
    if (value !== undefined) options[key] = Array.isArray(value) ? value : (value as string | boolean | number);
  }
  if (ownerId) options.ownerId = ownerId;
  if (terms.albumIds?.[0]) options.albumId = terms.albumIds[0];
  else if (terms.isNotInAlbum) options.isNotInAlbum = true;
  else if (terms.isInAlbum) options.isInAlbum = true;
  if (sort === "asc" || sort === "desc") options.order = sort;
  return options;
}
