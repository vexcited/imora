// the search endpoints, and asset responses turned into grid tiles.

import { api } from "../api";
import type { TimelineAsset } from "../timeline/api";
import type { Asset } from "../viewer/api";

export type AssetType = "IMAGE" | "VIDEO" | "AUDIO" | "OTHER";

/** the flat search fields gallery's search page puts in its url. */
export type SearchTerms = Partial<{
  query: string;
  queryAssetId: string;
  originalFileName: string;
  description: string;
  ocr: string;
  personIds: string[];
  tagIds: string[];
  albumIds: string[];
  city: string;
  state: string;
  country: string;
  make: string;
  model: string;
  lensModel: string;
  takenAfter: string;
  takenBefore: string;
  type: AssetType;
  isFavorite: boolean;
  isNotInAlbum: boolean;
  isInAlbum: boolean;
  rating: number;
  visibility: "archive" | "timeline";
}>;

export type SearchPage = { items: Asset[]; nextPage: string | null };

type SearchResponse = { assets: { items: Asset[]; count: number; nextPage: string | null } };

export type FilterPerson = { id: string; name: string; primaryProfile?: { type: string; id: string } };
export type FilterTag = { id: string; value: string };

/** what the filter panel may offer, `/search/suggestions/filters` or the smart facets. */
export type Filters = {
  countries: string[];
  cameraMakes: string[];
  tags: FilterTag[];
  people: FilterPerson[];
  ratings: number[];
  mediaTypes: string[];
  hasUnnamedPeople: boolean;
  hasFavorites: boolean;
  hasAssetsInAlbum: boolean;
  hasAssetsNotInAlbum: boolean;
  total?: number;
  cities?: string[];
  cameraModels?: string[];
};

/** `POST /search/options`: per option, how many assets it leaves with the other filters. */
export type SearchOptions = Partial<{
  people: (FilterPerson & { count: number; isSelected: boolean })[];
  tags: (FilterTag & { count: number; isSelected: boolean })[];
  countries: { country: string; count: number; cities: { city: string; count: number }[] }[];
  cameraMakes: { make: string; count: number; models: { model: string; count: number }[] }[];
  ratings: { rating: number; count: number }[];
  mediaTypes: { type: AssetType; count: number }[];
}>;

export type Place = { name: string; latitude: number; longitude: number; admin1name?: string; admin2name?: string };
export type ExploreSection = { fieldName: string; items: { value: string; data: Asset }[] };
export type SuggestionType = "country" | "state" | "city" | "camera-make" | "camera-model" | "camera-lens-model";

const isSmart = (terms: SearchTerms) => !!terms.query || !!terms.queryAssetId;
const widened = (terms: SearchTerms) => (terms.albumIds?.length || terms.visibility === "archive" ? void 0 : true);

/** the query string of a GET suggestion endpoint. */
export function params(values: Record<string, string | number | boolean | string[] | undefined>) {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(values)) {
    if (value === undefined) continue;
    for (const item of Array.isArray(value) ? value : [value]) search.append(key, String(item));
  }
  return search.size ? `?${search}` : "";
}

/** the filters of `terms` the suggestion endpoints understand. */
function filterParams(terms: SearchTerms) {
  return {
    personIds: terms.personIds,
    tagIds: terms.tagIds,
    country: terms.country,
    state: terms.state,
    city: terms.city,
    make: terms.make,
    model: terms.model,
    lensModel: terms.lensModel,
    rating: terms.rating,
    mediaType: terms.type,
    isFavorite: terms.isFavorite,
    isNotInAlbum: terms.isNotInAlbum,
    isInAlbum: terms.isInAlbum,
    takenAfter: terms.takenAfter,
    takenBefore: terms.takenBefore,
    albumId: terms.albumIds?.[0],
  };
}

export const search = {
  /** a page of results, smart search when there is a query like gallery's search page. */
  async page(terms: SearchTerms, page: number, language?: string): Promise<SearchPage> {
    // gallery's search page searches the timeline and the shared spaces on it.
    const body = { page, withExif: true, visibility: "timeline", withSharedSpaces: true, ...terms };
    const { assets } = isSmart(terms)
      ? await api<SearchResponse>("POST", "/search/smart", { ...body, language })
      : await api<SearchResponse>("POST", "/search/metadata", body);
    return { items: assets.items, nextPage: assets.nextPage };
  },
  /** what the filter panel offers for these terms, the smart facets narrow to the query's results. */
  async filters(terms: SearchTerms, language?: string): Promise<Filters> {
    if (isSmart(terms)) {
      const { query, queryAssetId, personIds, tagIds, albumIds, city, country, make, model, rating, type } = terms;
      return api<Filters>("POST", "/search/smart/facets", {
        query,
        queryAssetId,
        language,
        personIds,
        tagIds,
        albumIds,
        city,
        country,
        make,
        model,
        rating,
        type,
        isFavorite: terms.isFavorite,
        isNotInAlbum: terms.isNotInAlbum,
        isInAlbum: terms.isInAlbum,
        takenAfter: terms.takenAfter,
        takenBefore: terms.takenBefore,
        withSharedSpaces: !albumIds?.length || undefined,
      });
    }
    return api<Filters>(
      "GET",
      `/search/suggestions/filters${params({ ...filterParams(terms), withSharedSpaces: terms.albumIds?.length ? undefined : true })}`,
    );
  },
  /** the counts of the filter panel's options, over the same scope the results use. */
  options: (terms: SearchTerms, language?: string) =>
    api<SearchOptions>("POST", "/search/options", {
      ...terms,
      language: isSmart(terms) ? language : void 0,
      visibility: terms.visibility ?? "timeline",
      // the results search the timeline partners too. archive is the caller's own, it takes neither.
      withSharedSpaces: widened(terms),
      withPartners: widened(terms),
      dimensions: ["people", "tags", "places", "cameras", "ratings", "mediaTypes"],
    }),
  /** the values of one exif field under the other filters, cities of a country say. */
  suggestions: (type: SuggestionType, terms: SearchTerms) =>
    api<string[]>("GET", `/search/suggestions${params({ type, ...filterParams(terms) })}`),
  tags: () => api<FilterTag[]>("GET", "/search/suggestions/tags"),
  places: (name: string) => api<Place[]>("GET", `/search/places${params({ name })}`),
  cities: () => api<Asset[]>("GET", "/search/cities"),
  explore: () => api<ExploreSection[]>("GET", "/search/explore"),
  statistics: (terms: SearchTerms) =>
    api<{ total: number }>("POST", "/search/statistics", { visibility: "timeline", withSharedSpaces: true, ...terms }),
};

/** `0:01:02.500000`, the duration asset responses carry, in milliseconds. */
function durationMs(duration: Asset["duration"]) {
  if (typeof duration === "number") return duration;
  if (!duration) return null;
  const [h, m, s] = duration.split(":").map(Number);
  const ms = ((h || 0) * 3600 + (m || 0) * 60 + (s || 0)) * 1000;
  return ms > 0 ? ms : null;
}

/** a search result as a grid tile. */
export function toTile(asset: Asset): TimelineAsset {
  const exif = asset.exifInfo;
  let width = asset.width ?? exif?.exifImageWidth ?? null;
  let height = asset.height ?? exif?.exifImageHeight ?? null;
  // rotated exif dimensions describe the sensor, not the picture.
  if (!asset.width && ["5", "6", "7", "8"].includes(exif?.orientation ?? "")) [width, height] = [height, width];
  return {
    id: asset.id,
    ratio: width && height ? width / height : 1,
    isImage: asset.type === "IMAGE",
    isFavorite: !!asset.isFavorite,
    thumbhash: asset.thumbhash,
    local: new Date(asset.localDateTime),
    duration: asset.type === "VIDEO" ? durationMs(asset.duration) : null,
    stackCount: asset.stack?.assetCount ?? null,
    stackId: asset.stack?.id ?? null,
    livePhotoVideoId: asset.livePhotoVideoId ?? null,
    city: exif?.city ?? null,
  };
}
