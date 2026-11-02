// memory card titles, built from the facts rule memories store like gallery's `memory-card.ts`.

import type { Memory } from "./api";

type Context = Record<string, unknown>;

const plural = (count: number, one: string, other: string) => `${count.toLocaleString()} ${count === 1 ? one : other}`;
const photos = (count: number) => plural(count, "photo", "photos");

const text = (context: Context, key: string) =>
  typeof context[key] === "string" ? (context[key] as string) : undefined;
const number = (context: Context, key: string) =>
  typeof context[key] === "number" ? (context[key] as number) : undefined;

const monthYear = (context: Context) => {
  const year = number(context, "year");
  const month = number(context, "month");
  if (year === undefined || month === undefined) return undefined;
  return new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric", timeZone: "UTC" }).format(
    new Date(Date.UTC(year, month - 1, 1)),
  );
};

const SEASONS: Record<string, string> = { spring: "Spring", summer: "Summer", autumn: "Autumn", winter: "Winter" };
const THEMES: Record<string, string> = {
  sunset: "Sunsets",
  beach: "Beach days",
  food: "Food",
  mountains: "Mountains",
  snow: "Snow days",
  city_night: "City lights",
};

type Builder = (context: Context) => string | undefined;
const map = <T>(value: T | undefined, build: (value: T) => string) => (value === undefined ? undefined : build(value));

const TITLES: Record<string, Builder> = {
  birthday: (c) => map(text(c, "personName"), (name) => `Happy birthday, ${name}`),
  recent_trip: (c) => map(text(c, "placeLabel"), (place) => `Recent trip to ${place}`),
  trip_anniversary: (c) => map(text(c, "placeLabel"), (place) => `Your trip to ${place}`),
  month_recap: (c) => monthYear(c),
  favorites_throwback: (c) => map(monthYear(c), (when) => `Favorite moments from ${when}`),
  video_moments: (c) => map(monthYear(c), (when) => `Video moments from ${when}`),
  season_recap: (c) => {
    const season = SEASONS[text(c, "season") ?? ""];
    const year = number(c, "seasonYear");
    return season === undefined || year === undefined ? undefined : `${season} ${year}`;
  },
  themed: (c) => {
    const theme = THEMES[text(c, "theme") ?? ""];
    const year = number(c, "year");
    return theme === undefined || year === undefined ? undefined : `${theme} from ${year}`;
  },
  on_this_day_place: (c) => map(text(c, "city"), (city) => `On this day in ${city}`),
  people_together: (c) => {
    const a = text(c, "personAName");
    const b = text(c, "personBName");
    return a === undefined || b === undefined ? undefined : `${a} & ${b}`;
  },
  person_throwback: (c) => map(text(c, "personName"), (name) => `Times with ${name}`),
};

const countSubtitle: Builder = (c) => map(number(c, "count"), photos);

const SUBTITLES: Record<string, Builder> = {
  birthday: (c) =>
    text(c, "variant") === "recent"
      ? map(text(c, "personName"), (name) => `Recent photos of ${name}`)
      : "Photos from different years",
  recent_trip: (c) => {
    const assets = number(c, "assetCount");
    const days = number(c, "dayCount");
    return assets === undefined || days === undefined
      ? undefined
      : `${photos(assets)} over ${plural(days, "day", "days")}`;
  },
  trip_anniversary: (c) => {
    const years = number(c, "yearsAgo");
    const assets = number(c, "assetCount");
    const days = number(c, "dayCount");
    return years === undefined || assets === undefined || days === undefined
      ? undefined
      : `${plural(years, "year ago", "years ago")} · ${photos(assets)} over ${plural(days, "day", "days")}`;
  },
  month_recap: countSubtitle,
  season_recap: countSubtitle,
  themed: countSubtitle,
  favorites_throwback: (c) => map(number(c, "count"), (n) => plural(n, "favorite", "favorites")),
  video_moments: (c) => map(number(c, "count"), (n) => plural(n, "video", "videos")),
  on_this_day_place: (c) => {
    const count = number(c, "count");
    const years =
      Array.isArray(c.years) && c.years.every((y) => typeof y === "number") ? (c.years as number[]) : undefined;
    if (count === undefined || years === undefined) return undefined;
    if (years.length < 2) return photos(count);
    if (years.length === 2) return `${photos(count)} from ${years[0]} and ${years[1]}`;
    if (years.length === 3) return `${photos(count)} from ${years[0]}, ${years[1]} and ${years[2]}`;
    return `${photos(count)} across ${years.length} years`;
  },
  people_together: (c) => {
    const count = number(c, "count");
    const when = monthYear(c);
    return count === undefined || when === undefined ? undefined : `${photos(count)} together · ${when}`;
  },
  person_throwback: (c) => {
    const count = number(c, "count");
    const when = monthYear(c);
    return count === undefined || when === undefined ? undefined : `${photos(count)} · ${when}`;
  },
};

function build(memory: Memory, builders: Record<string, Builder>) {
  if (memory.type !== "rule") return undefined;
  const rule = typeof memory.data.ruleId === "string" ? memory.data.ruleId : undefined;
  const context = (memory.data.context ?? {}) as Context;
  return rule === undefined ? undefined : builders[rule]?.(context);
}

/** `memoryLaneTitle`: an on this day memory reads "3 years ago" on its day, its date on the others. */
export function memoryTitle(memory: Memory, now = new Date()) {
  if (memory.title) return memory.title;
  if (memory.type === "on_this_day" && typeof memory.data.year === "number") {
    const at = new Date(memory.memoryAt);
    if (at.getUTCDate() === now.getDate() && at.getUTCMonth() === now.getMonth()) {
      return `${plural(now.getFullYear() - memory.data.year, "year", "years")} ago`;
    }
    return at.toLocaleDateString(void 0, { dateStyle: "medium", timeZone: "UTC" });
  }
  return build(memory, TITLES) ?? "Unknown";
}

export const isBirthday = (memory: Memory) => memory.type === "rule" && memory.data.ruleId === "birthday";

const ORDINALS: Record<string, string> = { one: "st", two: "nd", few: "rd", other: "th" };
const ordinal = new Intl.PluralRules("en", { type: "ordinal" });

/** "5th birthday" for a photo of a birthday memory, from the birth year the rule stores. */
export function birthdayAge(memory: Memory, localDateTime: string) {
  if (!isBirthday(memory)) return void 0;
  const born = number((memory.data.context ?? {}) as Context, "year");
  if (born === void 0) return void 0;
  const age = new Date(localDateTime).getUTCFullYear() - born;
  return age >= 0 ? `${age}${ORDINALS[ordinal.select(age)]} birthday` : void 0;
}

export function memorySubtitle(memory: Memory) {
  return memory.subtitle || build(memory, SUBTITLES) || "";
}

/** memories are generated ahead of time, the ones not shown yet sort first. */
export const isUpcoming = (memory: Memory) => !!memory.showAt && Date.parse(memory.showAt) > Date.now();
