// search terms live in the url like on gallery's search page, `/search?query=<json>`.

import { cameraName } from "../viewer/format";
import type { SearchTerms } from "./api";

export type SearchMode = "smart" | "originalFileName" | "description" | "ocr";

export const MODES: { id: SearchMode; label: string; hint: string }[] = [
  { id: "smart", label: "Smart", hint: "Describe what is in the photo" },
  { id: "originalFileName", label: "File name", hint: "Part of a file name" },
  { id: "description", label: "Description", hint: "Words in a description" },
  { id: "ocr", label: "Text", hint: "Text that appears in the photo" },
];

export function searchUrl(terms: SearchTerms) {
  const clean = Object.fromEntries(
    Object.entries(terms).filter(
      ([, value]) => value !== undefined && value !== "" && !(Array.isArray(value) && !value.length),
    ),
  );
  return `/search?${new URLSearchParams({ query: JSON.stringify(clean) })}`;
}

/** a plain `/search?query=beach`, or json that is no object, is a text search. */
export function readTerms(query: string | undefined): SearchTerms {
  if (!query) return {};
  try {
    const parsed = JSON.parse(query);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) return parsed;
  } catch {
    // not json, the text itself is the query.
  }
  return { query };
}

/** the terms for text typed in `mode`, keeping the filters already set. */
export function withText(terms: SearchTerms, mode: SearchMode, text: string): SearchTerms {
  const { query, queryAssetId, originalFileName, description, ocr, ...filters } = terms;
  const value = text.trim();
  return value ? { ...filters, [mode === "smart" ? "query" : mode]: value } : filters;
}

/** which text field the terms search, and its value. */
export function textOf(terms: SearchTerms): { mode: SearchMode; text: string } {
  if (terms.originalFileName) return { mode: "originalFileName", text: terms.originalFileName };
  if (terms.description) return { mode: "description", text: terms.description };
  if (terms.ocr) return { mode: "ocr", text: terms.ocr };
  return { mode: "smart", text: terms.query ?? "" };
}

const RECENT_KEY = "imora.search.recent";

/** the last searches, per browser. */
export function recentSearches(): SearchTerms[] {
  try {
    const list = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(list) ? list : [];
  } catch {
    return [];
  }
}

export function rememberSearch(terms: SearchTerms) {
  const key = JSON.stringify(terms);
  if (key === "{}") return;
  try {
    const list = recentSearches().filter((item) => JSON.stringify(item) !== key);
    localStorage.setItem(RECENT_KEY, JSON.stringify([terms, ...list].slice(0, 6)));
  } catch {
    // storage can be refused, the list then just stays empty.
  }
}

export function forgetSearches() {
  try {
    localStorage.removeItem(RECENT_KEY);
  } catch {
    // nothing to forget.
  }
}

const dateLabel = (iso: string) =>
  new Date(iso).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric", timeZone: "UTC" });

/** a short line describing the terms, for recent searches. */
export function describe(terms: SearchTerms, names: Record<string, string> = {}) {
  const parts: string[] = [];
  const { text } = textOf(terms);
  if (text) parts.push(`“${text}”`);
  if (terms.queryAssetId) parts.push("Similar photos");
  for (const id of terms.personIds ?? []) parts.push(names[id] ?? "Person");
  const place = [terms.city, terms.state, terms.country].filter(Boolean).join(", ");
  if (place) parts.push(place);
  const camera = cameraName(terms.make, terms.model);
  if (camera) parts.push(camera);
  if (terms.takenAfter || terms.takenBefore) parts.push("Date range");
  return parts.join(" · ") || "Everything";
}

export type Chip = { key: string; label: string; remove: (terms: SearchTerms) => SearchTerms };

const without = (key: keyof SearchTerms) => (terms: SearchTerms) => {
  const next = { ...terms };
  delete next[key];
  return next;
};

/** one removable chip per active filter, names resolve ids of people, tags and albums. */
export function chips(terms: SearchTerms, names: Record<string, string>): Chip[] {
  const list: Chip[] = [];
  const { mode, text } = textOf(terms);
  if (text) {
    const prefix = mode === "smart" ? "" : `${MODES.find((m) => m.id === mode)!.label}: `;
    list.push({ key: "text", label: `${prefix}${text}`, remove: without(mode === "smart" ? "query" : mode) });
  }
  if (terms.queryAssetId) list.push({ key: "similar", label: "Similar photos", remove: without("queryAssetId") });
  for (const id of terms.personIds ?? []) {
    list.push({
      key: `person:${id}`,
      label: names[id] || "Person",
      remove: (t) => ({ ...t, personIds: t.personIds?.filter((p) => p !== id) }),
    });
  }
  for (const id of terms.tagIds ?? []) {
    list.push({
      key: `tag:${id}`,
      label: `#${names[id] ?? "tag"}`,
      remove: (t) => ({ ...t, tagIds: t.tagIds?.filter((p) => p !== id) }),
    });
  }
  for (const id of terms.albumIds ?? []) {
    list.push({
      key: `album:${id}`,
      label: names[id] ?? "Album",
      remove: (t) => ({ ...t, albumIds: t.albumIds?.filter((p) => p !== id) }),
    });
  }
  for (const key of ["city", "state", "country", "make", "model", "lensModel"] as const) {
    if (terms[key]) list.push({ key, label: terms[key]!, remove: without(key) });
  }
  if (terms.takenAfter)
    list.push({ key: "after", label: `From ${dateLabel(terms.takenAfter)}`, remove: without("takenAfter") });
  if (terms.takenBefore)
    list.push({ key: "before", label: `Until ${dateLabel(terms.takenBefore)}`, remove: without("takenBefore") });
  if (terms.type)
    list.push({ key: "type", label: terms.type === "VIDEO" ? "Videos" : "Photos", remove: without("type") });
  if (terms.rating)
    list.push({ key: "rating", label: `${"★".repeat(terms.rating)} and up`, remove: without("rating") });
  if (terms.isFavorite) list.push({ key: "favorite", label: "Favorites", remove: without("isFavorite") });
  if (terms.isInAlbum) list.push({ key: "inAlbum", label: "In an album", remove: without("isInAlbum") });
  if (terms.isNotInAlbum) list.push({ key: "notInAlbum", label: "Not in any album", remove: without("isNotInAlbum") });
  if (terms.visibility === "archive") list.push({ key: "archive", label: "Archive", remove: without("visibility") });
  return list;
}
