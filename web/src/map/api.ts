import { api } from "../api";
import { params, type SearchTerms } from "../search/api";

export type MapMarker = {
  id: string;
  lat: number;
  lon: number;
  city: string | null;
  state: string | null;
  country: string | null;
};

/** the corners of a cluster or of the visible area. */
export type Bounds = { west: number; south: number; east: number; north: number };

/** gallery's `mapSettings`, kept in the browser under the same key. */
export type MapSettings = {
  allowDarkMode: boolean;
  includeArchived: boolean;
  onlyFavorites: boolean;
  withPartners: boolean;
  withSharedAlbums: boolean;
  showAssetPanel: boolean;
  relativeDate: string;
  dateAfter?: string;
  dateBefore?: string;
};

const SETTINGS_KEY = "map-settings";
const DEFAULT_SETTINGS: MapSettings = {
  allowDarkMode: true,
  includeArchived: false,
  onlyFavorites: false,
  withPartners: false,
  withSharedAlbums: false,
  showAssetPanel: false,
  relativeDate: "",
};

export function readMapSettings(): MapSettings {
  try {
    return { ...DEFAULT_SETTINGS, ...JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? "{}") };
  } catch {
    return DEFAULT_SETTINGS;
  }
}

export function writeMapSettings(settings: MapSettings) {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
  } catch {
    // private windows can refuse storage, the settings then last until the page closes.
  }
}

/**
 * `buildMapMarkerOptions`: the map page's filters as `/gallery/map/markers` parameters, across the
 * shared spaces on the timeline like gallery's map.
 */
export const filteredMarkers = (terms: SearchTerms) =>
  api<MapMarker[]>(
    "GET",
    `/gallery/map/markers${params({
      withSharedSpaces: true,
      personIds: terms.personIds,
      tagIds: terms.tagIds,
      make: terms.make,
      model: terms.model,
      lensModel: terms.lensModel,
      rating: terms.rating,
      isFavorite: terms.isFavorite,
      isNotInAlbum: terms.isNotInAlbum || undefined,
      isInAlbum: terms.isInAlbum || undefined,
      city: terms.city,
      country: terms.country,
      state: terms.state,
      description: terms.description?.trim() || undefined,
      originalFileName: terms.originalFileName?.trim() || undefined,
      ocr: terms.ocr?.trim() || undefined,
      albumId: terms.albumIds?.[0],
      type: terms.type,
      takenAfter: terms.takenAfter,
      takenBefore: terms.takenBefore,
    })}`,
  );

/** `/map/markers` with the map settings, what gallery's map component loads on its own. */
export function settingsMarkers(settings: MapSettings) {
  let after = settings.dateAfter || undefined;
  let before = settings.dateBefore || undefined;
  if (settings.relativeDate) {
    const match = /^P(\d+)([DWMY])$/.exec(settings.relativeDate);
    before = undefined;
    after = undefined;
    if (match) {
      const date = new Date();
      const amount = Number(match[1]);
      if (match[2] === "D") date.setDate(date.getDate() - amount);
      if (match[2] === "W") date.setDate(date.getDate() - amount * 7);
      if (match[2] === "M") date.setMonth(date.getMonth() - amount);
      if (match[2] === "Y") date.setFullYear(date.getFullYear() - amount);
      after = date.toISOString();
    }
  }
  return api<MapMarker[]>(
    "GET",
    `/map/markers${params({
      isArchived: settings.includeArchived || undefined,
      isFavorite: settings.onlyFavorites || undefined,
      fileCreatedAfter: after,
      fileCreatedBefore: before,
      withPartners: settings.withPartners || undefined,
      withSharedAlbums: settings.withSharedAlbums || undefined,
      withSharedSpaces: true,
    })}`,
  );
}

export const reverseGeocode = (lat: number, lon: number) =>
  api<{ city: string | null; state: string | null; country: string | null }[]>(
    "GET",
    `/map/reverse-geocode${params({ lat, lon })}`,
  );
