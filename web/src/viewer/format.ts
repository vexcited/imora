// how the viewer writes asset details.

/** exposure times are stored as `1/250` or seconds. */
export function formatExposure(value: string | null) {
  if (!value) return null;
  if (value.includes("/")) return `${value} s`;
  const seconds = Number(value);
  if (!Number.isFinite(seconds)) return value;
  return seconds < 1 ? `1/${Math.round(1 / seconds)} s` : `${seconds} s`;
}

/** `getCameraName`: the make is left out when the model starts with one of its words, like `Canon EOS R5`. */
export const cameraName = (make?: string | null, model?: string | null) => {
  const brand = make?.trim() ?? "";
  const name = model?.trim() ?? "";
  if (!brand || !name) return brand || name;
  const lower = name.toLowerCase();
  const repeated = brand
    .toLowerCase()
    .split(/\s+/)
    .some((word) => lower.startsWith(word) && !/\w/.test(lower[word.length] ?? ""));
  return repeated ? name : `${brand} ${name}`;
};

export function formatBytes(bytes: number | null) {
  if (!bytes) return null;
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value.toFixed(value >= 10 || unit === 0 ? 0 : 1)} ${units[unit]}`;
}

/** the photographer's wall clock, which `localDateTime` stores as if it were utc. */
export function localDate(localDateTime: string) {
  return new Date(localDateTime);
}

/** minutes east of utc for `zone` at `instant`, zones are `UTC+2`, `UTC-03:30` or iana names. */
export function zoneOffset(zone: string, instant: number): number | null {
  const fixed = /^UTC(?:([+-])(\d{1,2})(?::?(\d{2}))?)?$/i.exec(zone);
  if (fixed) {
    if (!fixed[1]) return 0;
    const minutes = Number(fixed[2]) * 60 + Number(fixed[3] ?? 0);
    return fixed[1] === "-" ? -minutes : minutes;
  }
  try {
    const parts = new Intl.DateTimeFormat("en-US", {
      timeZone: zone,
      hourCycle: "h23",
      year: "numeric",
      month: "numeric",
      day: "numeric",
      hour: "numeric",
      minute: "numeric",
      second: "numeric",
    }).formatToParts(instant);
    const get = (type: string) => Number(parts.find((part) => part.type === type)?.value);
    const wall = Date.UTC(get("year"), get("month") - 1, get("day"), get("hour"), get("minute"), get("second"));
    return Math.round((wall - Math.floor(instant / 1000) * 1000) / 60_000);
  } catch {
    return null;
  }
}

/** when a photo was taken, how gallery's detail panel reads it. */
export function takenAt(asset: {
  localDateTime: string;
  fileCreatedAt?: string;
  exifInfo?: { dateTimeOriginal: string | null; timeZone: string | null };
}) {
  const original = asset.exifInfo?.dateTimeOriginal;
  const zone = asset.exifInfo?.timeZone;
  if (original && zone) {
    const instant = Date.parse(original);
    const offset = zoneOffset(zone, instant);
    if (offset !== null && Number.isFinite(instant)) {
      const iana = !/^UTC/i.test(zone);
      return { wall: new Date(instant + offset * 60_000), offset, zone: iana ? zone : formatOffset(offset) };
    }
  }
  const offset = offsetMinutes(asset.localDateTime, asset.fileCreatedAt);
  return { wall: localDate(asset.localDateTime), offset, zone: formatOffset(offset) };
}

/** `-12:00` to `+14:00` in the steps real zones use, as minutes. */
export const OFFSETS = [
  -720, -660, -600, -570, -540, -480, -420, -360, -300, -240, -210, -180, -120, -60, 0, 60, 120, 180, 210, 240, 270,
  300, 330, 345, 360, 390, 420, 480, 525, 540, 570, 600, 630, 660, 720, 765, 780, 840,
];

export function formatDay(date: Date) {
  return date.toLocaleDateString(undefined, {
    weekday: "long",
    month: "long",
    day: "numeric",
    year: "numeric",
    timeZone: "UTC",
  });
}

/** `Wed, Aug 3, 2022`, for the viewer's top bar. */
export function formatShortDay(date: Date) {
  return date.toLocaleDateString(undefined, {
    weekday: "short",
    month: "short",
    day: "numeric",
    year: "numeric",
    timeZone: "UTC",
  });
}

export function formatTime(date: Date) {
  return date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit", timeZone: "UTC" });
}

/** "UTC+2" for the offset between the local and the absolute time, in minutes. */
export function formatOffset(minutes: number) {
  if (minutes === 0) return "UTC";
  const sign = minutes < 0 ? "-" : "+";
  const hours = Math.floor(Math.abs(minutes) / 60);
  const rest = Math.abs(minutes) % 60;
  return `UTC${sign}${hours}${rest ? `:${String(rest).padStart(2, "0")}` : ""}`;
}

/** the offset of a photo, from its local and absolute times. */
export function offsetMinutes(localDateTime: string, fileCreatedAt?: string) {
  if (!fileCreatedAt) return 0;
  return Math.round((Date.parse(localDateTime) - Date.parse(fileCreatedAt)) / 60_000);
}

/** a person's age when the photo was taken. */
export function ageAt(birthDate: string, taken: Date) {
  const birth = new Date(`${birthDate}T00:00:00Z`);
  let years = taken.getUTCFullYear() - birth.getUTCFullYear();
  const before =
    taken.getUTCMonth() < birth.getUTCMonth() ||
    (taken.getUTCMonth() === birth.getUTCMonth() && taken.getUTCDate() < birth.getUTCDate());
  if (before) years--;
  return years >= 0 ? years : null;
}

export function formatDuration(value: string | number | null) {
  let ms: number | null = typeof value === "number" ? value : null;
  if (typeof value === "string") {
    const parts = value.split(":").map(Number);
    if (parts.length === 3 && parts.every(Number.isFinite)) ms = ((parts[0] * 60 + parts[1]) * 60 + parts[2]) * 1000;
  }
  if (ms === null) return null;
  const seconds = Math.round(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}
