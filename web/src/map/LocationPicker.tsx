// gallery's `GeolocationPointPickerModal`: search a place, type coordinates or click the map.

import { createEffect, createSignal, lazy, untrack, For, Loading, Show } from "solid-js";

import Dialog from "../components/Dialog";
import { search, type Place } from "../search/api";
import { readMapSettings } from "./api";
import { isDark } from "../theme";

const MapView = lazy(() => import("./MapView"));

export type Point = { lat: number; lon: number };

/** remembered like gallery's `geolocationManager.lastPoint`, the next picker opens there. */
let lastPoint: Point | undefined;

export default function LocationPicker(props: {
  open: boolean;
  /** the current place, the map opens on it. */
  point?: Point;
  onClose: () => void;
  onPick: (point: Point) => void;
}) {
  const [point, setPoint] = createSignal<Point | undefined>(untrack(() => props.point));
  const [query, setQuery] = createSignal("");
  const [places, setPlaces] = createSignal<Place[]>([]);
  const [busy, setBusy] = createSignal(false);
  // where the map looks, moved by a searched place or typed coordinates, not by a click.
  const [view, setView] = createSignal<Point | undefined>(untrack(() => props.point) ?? lastPoint);
  // each opening starts from the current place, or where the last pick was.
  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      const start = untrack(() => props.point);
      setPoint(start);
      setView(start ?? lastPoint);
      setQuery("");
      setPlaces([]);
    },
  );
  const jump = (next: Point) => {
    setPoint(next);
    setView(next);
  };
  const dark = untrack(() => readMapSettings().allowDarkMode && isDark());

  // `handleSearchPlaces`: a `lat, lng` pair is used as typed, anything else searches places.
  let timer: number | undefined;
  let latest = 0;
  const onSearch = (text: string) => {
    setQuery(text);
    clearTimeout(timer);
    if (!text) return setPlaces([]);
    setBusy(true);
    timer = window.setTimeout(() => {
      const parts = text.split(",").map((part) => part.trim());
      if (parts.length === 2) {
        const [lat, lon] = parts.map(Number);
        if (!Number.isNaN(lat) && !Number.isNaN(lon) && lat >= -90 && lat <= 90 && lon >= -180 && lon <= 180) {
          setPlaces([]);
          setBusy(false);
          jump({ lat, lon });
          return;
        }
      }
      const mine = ++latest;
      search.places(text).then(
        (found) => mine === latest && (setPlaces(found.slice(0, 5)), setBusy(false)),
        () => mine === latest && (setPlaces([]), setBusy(false)),
      );
    }, 300);
  };

  const confirm = () => {
    const picked = point();
    if (!picked) return;
    lastPoint = picked;
    props.onPick(picked);
  };

  return (
    <Dialog
      open={props.open}
      title="Change location"
      wide
      onClose={props.onClose}
      footer={
        <>
          <button class="btn-secondary" onClick={props.onClose}>
            Cancel
          </button>
          <button class="btn-primary" disabled={!point()} onClick={confirm}>
            Confirm
          </button>
        </>
      }
    >
      <div class="grid gap-3">
        <div class="relative z-2">
          <input
            class="field"
            placeholder="Search places"
            value={query()}
            onInput={(event) => onSearch(event.currentTarget.value)}
          />
          <Show when={busy()}>
            <span class="absolute right-3 top-1/2 -translate-y-1/2 text-[12px] muted">Searching...</span>
          </Show>
          <Show when={places().length}>
            <div class="surface absolute inset-x-0 top-full mt-1 overflow-hidden border border-hairline shadow-lg dark:border-hairline-dark">
              <For each={places()}>
                {(place) => (
                  <button
                    class="menu-item w-full"
                    onClick={() => {
                      jump({ lat: place.latitude, lon: place.longitude });
                      setPlaces([]);
                    }}
                  >
                    <span class="truncate">
                      {[place.name, place.admin1name, place.admin2name].filter(Boolean).join(", ")}
                    </span>
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>
        <p class="text-[13px] muted">Pick a location</p>
        <div class="h-100 overflow-hidden rounded-2xl">
          <Show when={props.open}>
            <Loading fallback={<div class="size-full bg-black/5 dark:bg-white/5" />}>
              <MapView
                markers={[]}
                simplified
                dark={dark}
                center={view()}
                zoom={view() ? 12.5 : 1}
                point={point()}
                onClickPoint={setPoint}
              />
            </Loading>
          </Show>
        </div>
        <div class="grid gap-3 sm:grid-cols-2">
          <label class="grid gap-1 text-[13px]">
            <span class="muted">Latitude</span>
            <input
              class="field"
              type="number"
              step="any"
              min="-90"
              max="90"
              value={point()?.lat ?? ""}
              onChange={(event) => {
                const lat = Number(event.currentTarget.value);
                if (event.currentTarget.value !== "" && lat >= -90 && lat <= 90) jump({ lat, lon: point()?.lon ?? 0 });
              }}
            />
          </label>
          <label class="grid gap-1 text-[13px]">
            <span class="muted">Longitude</span>
            <input
              class="field"
              type="number"
              step="any"
              min="-180"
              max="180"
              value={point()?.lon ?? ""}
              onChange={(event) => {
                const lon = Number(event.currentTarget.value);
                if (event.currentTarget.value !== "" && lon >= -180 && lon <= 180)
                  jump({ lat: point()?.lat ?? 0, lon });
              }}
            />
          </label>
        </div>
      </div>
    </Dialog>
  );
}
