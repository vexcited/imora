// the memories endpoints, and the list the memory pages share.

import { createSignal } from "solid-js";

import { api } from "../api";
import type { Asset } from "../viewer/api";
import { isBirthday, isUpcoming } from "./format";

export type Memory = {
  id: string;
  createdAt: string;
  updatedAt: string;
  memoryAt: string;
  seenAt?: string;
  showAt?: string;
  hideAt?: string;
  ownerId: string;
  type: "on_this_day" | "rule";
  data: Record<string, unknown>;
  title?: string;
  subtitle?: string;
  isSaved: boolean;
  assets: Asset[];
};

export type MemorySearch = Partial<{ id: string; isSaved: boolean; isUpcoming: boolean; order: "asc" | "desc" }>;

function query(params: MemorySearch) {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value !== undefined) search.set(key, String(value));
  }
  return search.size ? `?${search}` : "";
}

export const memories = {
  search: (params: MemorySearch) => api<Memory[]>("GET", `/memories${query(params)}`),
  statistics: (params: MemorySearch) => api<{ total: number }>("GET", `/memories/statistics${query(params)}`),
  update: (id: string, changes: { isSaved?: boolean; seenAt?: string }) =>
    api<Memory>("PUT", `/memories/${id}`, changes),
  remove: (id: string) => api<void>("DELETE", `/memories/${id}`),
  removeAssets: (id: string, ids: string[]) =>
    api<{ id: string; success: boolean }[]>("DELETE", `/memories/${id}/assets`, { ids }),
};

// gallery keeps these two switches in the browser, not in the user's preferences.
export type MemoryPreferences = { showUpcoming: boolean; onlyFavorites: boolean };

const PREFERENCES_KEY = "imora.memories";
const DEFAULTS: MemoryPreferences = { showUpcoming: false, onlyFavorites: false };

function readPreferences(): MemoryPreferences {
  try {
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(PREFERENCES_KEY) ?? "{}") };
  } catch {
    return DEFAULTS;
  }
}

const [preferences, setStoredPreferences] = createSignal<MemoryPreferences>(readPreferences());
export { preferences };

export function setPreferences(next: MemoryPreferences) {
  try {
    localStorage.setItem(PREFERENCES_KEY, JSON.stringify(next));
  } catch {
    // private windows may refuse storage, the choice then lasts for the visit.
  }
  setStoredPreferences(next);
  void loadMemories(true);
}

export const hasPreferences = () =>
  preferences().showUpcoming !== DEFAULTS.showUpcoming || preferences().onlyFavorites !== DEFAULTS.onlyFavorites;

/** `applyPreferences`: newest first, favorites only and upcoming ones on request. */
const filters = (): MemorySearch => ({
  order: "desc",
  isSaved: preferences().onlyFavorites ? true : undefined,
  isUpcoming: preferences().showUpcoming ? undefined : false,
});

const [list, setList] = createSignal<Memory[]>();
const [total, setTotal] = createSignal<number>();
export { list as memoryList, total as memoryTotal };

let loading: Promise<Memory[]> | undefined;

/** the memories of the memories page, fetched once and shared by explore and the memory viewer. */
export function loadMemories(force = false) {
  if (loading && !force) return loading;
  const params = filters();
  loading = Promise.all([memories.search(params), memories.statistics(params)]).then(([found, stats]) => {
    // birthdays lead the memories shown now, upcoming ones keep their place on top.
    const rank = (memory: Memory) => (isUpcoming(memory) ? 0 : isBirthday(memory) ? 1 : 2);
    const items = found.toSorted((a, b) => rank(a) - rank(b));
    setList(items);
    setTotal(stats.total);
    return items;
  });
  loading.catch(() => (loading = undefined));
  return loading;
}

/** a memory outside the loaded list, like a link to an older one, slotted in by date. */
export async function loadMemory(id: string) {
  const items = await loadMemories();
  const known = items.find((memory) => memory.id === id);
  if (known) return known;
  const [found] = await memories.search({ id }).catch(() => []);
  if (!found) return undefined;
  setList((current) => {
    const next = [...(current ?? [])];
    const index = next.findIndex((memory) => memory.memoryAt < found.memoryAt);
    next.splice(index === -1 ? next.length : index, 0, found);
    return next;
  });
  return found;
}

export function updateMemory(id: string, change: (memory: Memory) => Memory | undefined) {
  setList((current) =>
    current?.flatMap((memory) => {
      if (memory.id !== id) return [memory];
      const next = change(memory);
      return next ? [next] : [];
    }),
  );
}

/** drops assets that left the library, and memories left empty. */
export function hideAssets(ids: string[]) {
  const gone = new Set(ids);
  setList((current) =>
    current
      ?.map((memory) => ({ ...memory, assets: memory.assets.filter((asset) => !gone.has(asset.id)) }))
      .filter((memory) => memory.assets.length > 0),
  );
}

// gallery's `scrollMemory`: where /memories was scrolled when a memory opened, so closing it returns there.
let listScroll: number | undefined;
export const rememberListScroll = (y: number | undefined) => (listScroll = y);
export const takeListScroll = () => {
  const y = listScroll;
  listScroll = void 0;
  return y;
};
