// the timeline endpoints, and the columnar bucket payload turned into rows.

import { api } from "../api";

export type TimelineOptions = Record<string, string | string[] | number | boolean | undefined>;

export type Bucket = { timeBucket: string; count: number };

export type TimelineAsset = {
  id: string;
  ratio: number;
  isImage: boolean;
  isFavorite: boolean;
  thumbhash: string | null;
  // the photographer's wall clock, `fileCreatedAt` shifted by the recorded offset.
  local: Date;
  duration: number | null;
  stackCount: number | null;
  stackId: string | null;
  livePhotoVideoId: string | null;
  city: string | null;
  ownerId?: string;
  /** with `withCoordinates`. */
  latitude?: number | null;
  longitude?: number | null;
};

type BucketPayload = {
  id: string[];
  ratio: number[];
  isImage: boolean[];
  isFavorite: boolean[];
  thumbhash: (string | null)[];
  fileCreatedAt: string[];
  localOffsetHours: number[];
  createdAt: string[];
  duration: (number | null)[];
  stack?: ([string, string] | null)[];
  livePhotoVideoId: (string | null)[];
  city?: (string | null)[];
  ownerId?: string[];
  latitude?: (number | null)[];
  longitude?: (number | null)[];
};

// postgres timestamps carry no zone and up to six fractional digits, safari only parses three.
const utc = (timestamp: string) => Date.parse(`${timestamp.replace(/(\.\d{3})\d+/, "$1")}Z`);

function query(options: TimelineOptions, extra: Record<string, string> = {}) {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries({ ...options, ...extra })) {
    // lists repeat their key, like gallery's sdk.
    if (Array.isArray(value)) for (const item of value) params.append(key, item);
    else if (value !== undefined) params.set(key, String(value));
  }
  return params.toString();
}

export const getBuckets = (options: TimelineOptions) => api<Bucket[]>("GET", `/timeline/buckets?${query(options)}`);

export async function getBucket(options: TimelineOptions, timeBucket: string): Promise<TimelineAsset[]> {
  const payload = await api<BucketPayload>("GET", `/timeline/bucket?${query(options, { timeBucket })}`);
  // ordered by date added, days group by the utc date of the upload like gallery.
  const added = options.orderBy === "createdAt";
  return payload.id.map((id, i) => ({
    id,
    ratio: payload.ratio[i] || 1,
    isImage: payload.isImage[i],
    isFavorite: payload.isFavorite[i],
    thumbhash: payload.thumbhash[i],
    local: added
      ? new Date(utc(payload.createdAt[i]))
      : new Date(utc(payload.fileCreatedAt[i]) + payload.localOffsetHours[i] * 3_600_000),
    duration: payload.duration[i],
    stackCount: payload.stack?.[i] ? Number(payload.stack[i]![1]) : null,
    stackId: payload.stack?.[i]?.[0] ?? null,
    livePhotoVideoId: payload.livePhotoVideoId[i],
    city: payload.city?.[i] ?? null,
    ownerId: payload.ownerId?.[i],
    latitude: payload.latitude?.[i],
    longitude: payload.longitude?.[i],
  }));
}

/** the thumbnail of an asset, `share` holds the key or slug of a shared link. */
export function thumbnailUrl(
  asset: { id: string; thumbhash: string | null },
  share?: Record<string, string>,
  size = "thumbnail",
) {
  const params = new URLSearchParams({ size, edited: "true", ...share });
  if (asset.thumbhash) params.set("c", asset.thumbhash);
  return `/api/assets/${asset.id}/thumbnail?${params}`;
}

/** the key or slug of a shared link among timeline options. */
export function shareParams(options: TimelineOptions): Record<string, string> | undefined {
  if (typeof options.key === "string") return { key: options.key };
  if (typeof options.slug === "string") return { slug: options.slug };
  return undefined;
}
