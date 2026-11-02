// gallery's `duplicate-utils`: the details of each photo in a group, only those that differ are
// shown, so the choice of what to keep comes down to what sets them apart.

import { formatBytes } from "../sharing/api";
import type { Asset } from "../viewer/api";

type Field = { title: string; keys: string[]; render: (asset: Asset) => string; tooltip?: (asset: Asset) => string };

const unknown = "Unknown";
const day = (iso?: string | null) =>
  iso
    ? new Date(iso).toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" })
    : unknown;

/** `truncateMiddle`: long paths keep their file name. */
function truncateMiddle(path: string, max = 50) {
  if (path.length <= max) return path;
  const slash = path.lastIndexOf("/");
  const tail = slash === -1 ? path : path.slice(slash);
  if (tail.length >= max - 3) {
    const half = Math.floor((max - 3) / 2);
    return `${path.slice(0, half)}...${path.slice(-half)}`;
  }
  return `${path.slice(0, max - 3 - tail.length)}...${tail}`;
}

const size = (asset: Asset) => {
  const bytes = asset.exifInfo?.fileSizeInByte || 0;
  return bytes > 0 ? formatBytes(bytes) : "Invalid Data";
};
const resolution = (asset: Asset) =>
  asset.width && asset.height ? `${asset.width} x ${asset.height}` : "Invalid Data";

export const FIELDS: Field[] = [
  { title: "File name", keys: ["originalFileName"], render: (a) => a.originalFileName || unknown },
  {
    title: "Path",
    keys: ["originalPath"],
    render: (a) => truncateMiddle(a.originalPath ?? "") || unknown,
    tooltip: (a) => `Full path: ${a.originalPath ?? unknown}`,
  },
  { title: "File size", keys: ["fileSize"], render: size },
  { title: "Resolution", keys: ["resolution"], render: resolution },
  { title: "Created at", keys: ["fileCreatedAt"], render: (a) => day(a.fileCreatedAt) },
  { title: "Updated at", keys: ["fileModifiedAt"], render: (a) => day(a.fileModifiedAt) },
  {
    title: "Date taken",
    keys: ["dateTimeOriginal"],
    render: (a) =>
      a.exifInfo?.dateTimeOriginal
        ? new Date(a.exifInfo.dateTimeOriginal).toLocaleString(undefined, {
            dateStyle: "medium",
            timeStyle: "medium",
            timeZone: a.exifInfo.timeZone?.startsWith("UTC") ? undefined : (a.exifInfo.timeZone ?? undefined),
          })
        : unknown,
  },
  { title: "Time zone", keys: ["timeZone"], render: (a) => a.exifInfo?.timeZone || unknown },
  { title: "Modified", keys: ["modifyDate"], render: (a) => day(a.exifInfo?.modifyDate) },
  {
    title: "Location",
    keys: ["city", "state", "country"],
    render: (a) => [a.exifInfo?.city, a.exifInfo?.state, a.exifInfo?.country].filter(Boolean).join(", ") || unknown,
  },
  {
    title: "GPS",
    keys: ["latitude", "longitude"],
    render: (a) =>
      a.exifInfo?.latitude != null && a.exifInfo?.longitude != null
        ? `${a.exifInfo.latitude.toFixed(4)}, ${a.exifInfo.longitude.toFixed(4)}`
        : unknown,
  },
  { title: "Make", keys: ["make"], render: (a) => a.exifInfo?.make || unknown },
  { title: "Model", keys: ["model"], render: (a) => a.exifInfo?.model || unknown },
  { title: "Lens model", keys: ["lensModel"], render: (a) => a.exifInfo?.lensModel || unknown },
  {
    title: "Aperture",
    keys: ["fNumber"],
    render: (a) => (a.exifInfo?.fNumber == null ? unknown : `f/${a.exifInfo.fNumber.toFixed(1)}`),
  },
  {
    title: "Focal length",
    keys: ["focalLength"],
    render: (a) => (a.exifInfo?.focalLength == null ? unknown : `${a.exifInfo.focalLength} mm`),
  },
  { title: "ISO", keys: ["iso"], render: (a) => (a.exifInfo?.iso == null ? unknown : `ISO ${a.exifInfo.iso}`) },
  { title: "Exposure time", keys: ["exposureTime"], render: (a) => a.exifInfo?.exposureTime || unknown },
  { title: "Description", keys: ["description"], render: (a) => a.exifInfo?.description || unknown },
  {
    title: "Rating",
    keys: ["rating"],
    render: (a) => (a.exifInfo?.rating == null ? unknown : `${a.exifInfo.rating} stars`),
  },
  { title: "Orientation", keys: ["orientation"], render: (a) => a.exifInfo?.orientation || unknown },
  { title: "Projection type", keys: ["projectionType"], render: (a) => a.exifInfo?.projectionType || unknown },
];

function value(asset: Asset, key: string): unknown {
  switch (key) {
    case "fileCreatedAt":
    case "fileModifiedAt":
    case "originalFileName":
    case "originalPath":
      return (asset as Record<string, unknown>)[key];
    case "fileSize":
      return size(asset);
    case "resolution":
      return resolution(asset);
    default:
      return asset.exifInfo ? (asset.exifInfo as Record<string, unknown>)[key] : undefined;
  }
}

/** `normalizeForComparison`: dates by instant, numbers at the precision they show. */
function normalize(key: string, raw: unknown): unknown {
  if (raw == null) return null;
  if (["fileCreatedAt", "fileModifiedAt", "dateTimeOriginal", "modifyDate"].includes(key)) {
    const time = Date.parse(String(raw));
    return Number.isNaN(time) ? String(raw) : time;
  }
  if (typeof raw === "number") {
    if (key === "fNumber") return Number(raw.toFixed(1));
    if (key === "latitude" || key === "longitude") return Number(raw.toFixed(4));
    if (key === "focalLength") return Number(raw.toFixed(2));
  }
  return raw;
}

/** `computeDifferingMetadataFields`: the keys whose values differ within the group, a value missing on one photo included. */
export function differing(assets: Asset[]): Set<string> {
  const keys = new Set<string>();
  for (const field of FIELDS) {
    for (const key of field.keys) {
      const values = new Set(assets.map((asset) => normalize(key, value(asset, key))));
      if (values.size > 1) keys.add(key);
    }
  }
  return keys;
}
