import { api } from "../api";
import type { TimelineAsset } from "../timeline/api";

export type CleanupQueueName = "rewind" | "space_hogs" | "bursts" | "screenshots" | "blurry";
export type CountQueue = "space_hogs" | "bursts" | "screenshots" | "blurry" | "duplicates";
export type ListQueue = "space_hogs" | "bursts" | "screenshots" | "blurry";
export type QueueSlug = "space-hogs" | "bursts" | "screenshots" | "blurry";
export type Strictness = "lenient" | "balanced" | "strict";
export type BlurReason = "all" | "blurry" | "dark" | "bright";
export type TypeFilter = "all" | "image" | "video";

export type CleanupAsset = {
  id: string;
  type: "IMAGE" | "VIDEO" | "AUDIO" | "OTHER";
  originalFileName: string;
  localDateTime: string;
  thumbhash: string | null;
  width: number | null;
  height: number | null;
  duration: number | null;
  fileSize: number;
  isFavorite: boolean;
  inAlbum: boolean;
  city: string | null;
  kept: boolean;
  reason?: Exclude<BlurReason, "all">;
  sharpness?: number | null;
};

export type QueueCount = { count: number; bytes: number; analysedPercent?: number };
export type CalendarDay = { monthDay: number; assetCount: number; reviewedAt: string | null };
export type Calendar = { days: CalendarDay[]; daysReviewed: number; streak: number };
export type RewindYear = { year: number; count: number };
export type BurstGroup = {
  groupId: string;
  source: "burstId" | "timeWindow";
  assets: CleanupAsset[];
  suggestedKeepId: string;
};
export type QueuePage = { items: CleanupAsset[]; groups: BurstGroup[]; nextCursor: string | null };
export type CommitDto = {
  queue: CleanupQueueName;
  trashIds?: string[];
  favoriteIds?: string[];
  keepIds?: string[];
  completeMonthDay?: number;
};
export type CommitResult = {
  trashed: string[];
  favorited: number;
  kept: number;
  skipped: { id: string; reason: "not_found" | "out_of_scope" | "already_trashed" }[];
};

export type QueueOptions = Partial<{
  cursor: string;
  limit: number;
  strictness: Strictness;
  reason: BlurReason;
  hideFaces: boolean;
  type: TypeFilter;
  minSize: number;
}>;

const query = (options: QueueOptions) => {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(options)) {
    if (value !== void 0) params.set(key, String(value));
  }
  const text = params.toString();
  return text ? `?${text}` : "";
};

export const cleanup = {
  calendar: (tz: string) => api<Calendar>("GET", `/cleanup/calendar?tz=${encodeURIComponent(tz)}`),
  trash: () => api<{ count: number; bytes: number }>("GET", "/cleanup/trash"),
  count: (queue: CountQueue, options: QueueOptions = {}) =>
    api<QueueCount>("GET", `/cleanup/queues/${queue}/count${query(options)}`),
  page: (queue: ListQueue, options: QueueOptions = {}) =>
    api<QueuePage>("GET", `/cleanup/queues/${queue}${query(options)}`),
  years: (monthDay: number) => api<{ years: RewindYear[] }>("GET", `/cleanup/rewind/${monthDay}`),
  day: (monthDay: number, year: number) =>
    api<{ assets: CleanupAsset[] }>("GET", `/cleanup/rewind/${monthDay}/${year}`),
  commit: (dto: CommitDto) => api<CommitResult>("POST", "/cleanup/commit", dto),
  forget: (queue: CleanupQueueName, assetIds: string[]) =>
    api<void>("DELETE", "/cleanup/decisions", { queue, assetIds }),
  inSpaces: (assetIds: string[]) =>
    api<{ assetIds: string[]; externalAssetIds: string[] }>("POST", "/cleanup/in-spaces", { assetIds }),
};

/** the server refuses a commit or a lookup with more ids than this. */
export const MAX_IDS = 1000;
/** the server's default minimum for space hogs, 100 MiB. */
export const SPACE_HOG_DEFAULT_MIN_SIZE = 104_857_600;
export const SPACE_HOG_MIN_SIZES = [52_428_800, SPACE_HOG_DEFAULT_MIN_SIZE, 524_288_000, 1_073_741_824];
/** shots at most this far apart form a burst, the server's `CLEANUP_BURST_GAP_MS`. */
export const BURST_GAP_MS = 2000;

export const SLUGS: Record<QueueSlug, ListQueue> = {
  "space-hogs": "space_hogs",
  bursts: "bursts",
  screenshots: "screenshots",
  blurry: "blurry",
};

export const QUEUE_TITLES: Record<CountQueue, string> = {
  space_hogs: "Space hogs",
  bursts: "Bursts & series",
  screenshots: "Screenshots",
  duplicates: "Duplicates",
  blurry: "Blurry & botched",
};

export const REASON_LABELS: Record<Exclude<BlurReason, "all">, string> = {
  blurry: "Blurry",
  dark: "Too dark",
  bright: "Overexposed",
};

export const chunk = <T>(items: T[], size = MAX_IDS): T[][] => {
  const out: T[][] = [];
  for (let i = 0; i < items.length; i += size) out.push(items.slice(i, i + size));
  return out;
};

export const plural = (count: number, one: string, many: string) =>
  `${count.toLocaleString()} ${count === 1 ? one : many}`;

export const browserTimeZone = () => new Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";

export const todayMonthDay = (now = new Date()) => (now.getMonth() + 1) * 100 + now.getDate();

// a leap year, so 29 February is a date like any other.
const LEAP_YEAR = 2000;
const dateOf = (monthDay: number) => new Date(LEAP_YEAR, Math.floor(monthDay / 100) - 1, monthDay % 100);
const toMonthDay = (date: Date) => (date.getMonth() + 1) * 100 + date.getDate();

export const monthDayLabel = (monthDay: number) =>
  dateOf(monthDay).toLocaleDateString(undefined, { month: "long", day: "numeric" });

export const monthDayShortLabel = (monthDay: number) =>
  dateOf(monthDay).toLocaleDateString(undefined, { month: "short", day: "numeric" });

/** a `:monthDay` route parameter such as `923`, when it names a real date. */
export const parseMonthDay = (param: string | undefined): number | undefined => {
  if (!param || !/^[1-9]\d{2,3}$/.test(param)) return;
  const monthDay = Number(param);
  const month = Math.floor(monthDay / 100);
  const day = monthDay % 100;
  return month >= 1 && month <= 12 && day >= 1 && dateOf(monthDay).getMonth() === month - 1 ? monthDay : void 0;
};

/** the date `delta` days away, wrapping round the year. */
export const shiftMonthDay = (monthDay: number, delta: number) =>
  toMonthDay(new Date(LEAP_YEAR, Math.floor(monthDay / 100) - 1, (monthDay % 100) + delta));

/** the first date after `from`, round the year, with photos and not reviewed yet. */
export const nextUnreviewedDay = (days: CalendarDay[], from: number) => {
  const candidates = days
    .filter((day) => day.monthDay !== from && day.assetCount > 0 && !day.reviewedAt)
    .map((day) => day.monthDay)
    .sort((a, b) => a - b);
  return candidates.find((monthDay) => monthDay > from) ?? candidates[0];
};

export type ShadeScale = { quartiles: [number, number, number]; max: number };

/** quartiles of the dates with photos, so one very busy date does not wash out the others. */
export const shadeScale = (counts: number[]): ShadeScale => {
  const sorted = counts.filter((count) => count > 0).sort((a, b) => a - b);
  const at = (p: number) => sorted[Math.max(0, Math.ceil(p * sorted.length) - 1)] ?? 0;
  return { quartiles: [at(0.25), at(0.5), at(0.75)], max: sorted.at(-1) ?? 0 };
};

export const shadeLevel = (count: number, { quartiles: [q1, q2, q3], max }: ShadeScale) => {
  if (count <= 0 || max <= 0) return 0;
  if (count >= max) return 4;
  if (count <= q1) return 1;
  if (count <= q2) return 2;
  if (count <= q3) return 3;
  return 4;
};

/** the most common city among `assets`. */
export const dominantCity = (assets: { city: string | null }[]) => {
  const counts = new Map<string, number>();
  let best: string | null = null;
  for (const { city } of assets) {
    if (!city) continue;
    const count = (counts.get(city) ?? 0) + 1;
    counts.set(city, count);
    if (best === null || count > (counts.get(best) ?? 0)) best = city;
  }
  return best;
};

/** photos taken within `BURST_GAP_MS` of another, a hint that they sit in the bursts queue. */
export const burstMemberIds = (assets: CleanupAsset[]) => {
  const sorted = assets.map(({ id, localDateTime }) => ({ id, time: Date.parse(localDateTime) }));
  sorted.sort((a, b) => a.time - b.time);
  const ids = new Set<string>();
  for (let i = 1; i < sorted.length; i++) {
    if (sorted[i].time - sorted[i - 1].time > BURST_GAP_MS) continue;
    ids.add(sorted[i - 1].id);
    ids.add(sorted[i].id);
  }
  return ids;
};

/** a cleanup asset in the shape the timeline's tiles draw. */
export const toTile = (asset: CleanupAsset): TimelineAsset => ({
  id: asset.id,
  ratio: asset.width && asset.height ? asset.width / asset.height : 1,
  isImage: asset.type === "IMAGE",
  isFavorite: asset.isFavorite,
  thumbhash: asset.thumbhash,
  local: new Date(asset.localDateTime),
  duration: asset.type === "VIDEO" ? asset.duration : null,
  stackCount: null,
  stackId: null,
  livePhotoVideoId: null,
  city: asset.city,
});
