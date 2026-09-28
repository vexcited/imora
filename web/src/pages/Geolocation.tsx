// gallery's geolocation utility: pick a point from a photo that has one or from the map, select
// the photos missing a location, and apply it to them.

import { Title } from "@solidjs/meta";
import { createMemo, createSignal, onSettled, Show } from "solid-js";
import IconDeselect from "~icons/tabler/deselect";
import IconLocation from "~icons/tabler/map-pin";
import IconPencil from "~icons/tabler/pencil";

import { api } from "../api";
import ConfirmDialog from "../components/ConfirmDialog";
import { toast } from "../components/Toast";
import LocationPicker, { type Point } from "../map/LocationPicker";
import { getMe } from "../queries";
import type { TimelineAsset } from "../timeline/api";
import { createSelection } from "../timeline/selection";
import Timeline, { type TimelineController } from "../timeline/Timeline";

const hasGps = (asset: TimelineAsset) => asset.latitude != null && asset.longitude != null;

export default function Geolocation() {
  const user = createMemo(() => getMe());
  const picked = createSelection();
  const [point, setPoint] = createSignal<Point>();
  const [flashing, setFlashing] = createSignal(false);
  const [choosing, setChoosing] = createSignal(false);
  const [confirming, setConfirming] = createSignal(false);
  let shift = false;
  let controller: TimelineController | undefined;

  onSettled(() => {
    const track = (event: KeyboardEvent) => {
      shift = event.shiftKey;
      if (event.type === "keydown" && event.key === "Escape") picked.clear();
    };
    window.addEventListener("keydown", track);
    window.addEventListener("keyup", track);
    return () => {
      window.removeEventListener("keydown", track);
      window.removeEventListener("keyup", track);
    };
  });

  const isOwn = (asset: TimelineAsset) => !asset.ownerId || asset.ownerId === user()?.id;

  // `handleThumbnailClick`: shift selects anything, a photo with gps lends its point, others toggle.
  const onTile = (asset: TimelineAsset) => {
    if (shift) picked.selection.toggle(asset);
    else if (hasGps(asset)) {
      setPoint({ lat: asset.latitude!, lon: asset.longitude! });
      setFlashing(true);
      setTimeout(() => setFlashing(false), 1500);
    } else if (isOwn(asset)) picked.selection.toggle(asset);
  };

  const apply = async () => {
    const target = point();
    if (!target) return;
    setConfirming(false);
    const ids = picked
      .assets()
      .filter(isOwn)
      .map((asset) => asset.id);
    try {
      await api<void>("PUT", "/assets", { ids, latitude: target.lat, longitude: target.lon });
      picked.clear();
      controller?.refresh();
    } catch (error) {
      toast(`Unable to update the location: ${(error as Error).message}`);
    }
  };

  return (
    <>
      <Title>Manage location · Imora</Title>
      <div class="stage flex flex-col">
        <div class="flex flex-wrap items-center justify-end gap-2 border-b border-hairline px-4 py-2.5 dark:border-hairline-dark">
          <h1 class="display mr-auto text-xl">Manage location</h1>
          <p class="mr-2 hidden text-[12px] muted md:block">
            Click on an asset with GPS coordinates to use its location, or select a location directly from the map
          </p>
          <div class="flex items-center gap-2 rounded-2xl border border-hairline bg-grape/8 px-2 py-1 dark:border-hairline-dark">
            <span class="hidden font-mono text-[11px] muted md:inline">Selected GPS Coordinates</span>
            <span
              class={[
                "rounded-3xl px-2 py-0.5 font-mono text-sm text-grape transition dark:text-wisteria",
                { "scale-105 bg-grape font-semibold text-white": flashing() },
              ]}
              title="latitude, longitude"
            >
              {point() ? `${point()!.lat.toFixed(3)}, ${point()!.lon.toFixed(3)}` : "None"}
            </span>
          </div>
          <button class="btn-quiet" onClick={() => setChoosing(true)}>
            <IconPencil class="size-4.5" />
            <span class="hidden sm:inline">Choose on map</span>
          </button>
          <button class="btn-quiet" disabled={!picked.count()} onClick={picked.clear}>
            <IconDeselect class="size-4.5" />
            Unselect all
          </button>
          <button class="btn-primary" disabled={!picked.count() || !point()} onClick={() => setConfirming(true)}>
            <IconLocation class="size-4.5" />
            <span class="hidden sm:inline">Apply ({picked.count()})</span>
          </button>
        </div>
        <div class="relative min-h-0 flex-1">
          <Show when={user()}>
            <Timeline
              options={{ visibility: "timeline", withStacked: true, withPartners: true, withCoordinates: true }}
              selection={picked.selection}
              onTileClick={onTile}
              controller={(bound) => (controller = bound)}
              tileOverlay={(asset) => (
                <>
                  <Show when={!isOwn(asset)}>
                    <div class="pointer-events-none absolute inset-0 bg-black/40" />
                  </Show>
                  <span
                    class={[
                      "pointer-events-none absolute bottom-1 right-2 rounded-xl px-3 py-0.5 text-[11px]",
                      hasGps(asset) ? "bg-green-400 text-black" : "bg-danger text-white",
                    ]}
                  >
                    {hasGps(asset) ? asset.city || "GPS" : "No GPS"}
                  </span>
                </>
              )}
            />
          </Show>
        </div>
      </div>

      <LocationPicker
        open={choosing()}
        point={point()}
        onClose={() => setChoosing(false)}
        onPick={(next) => {
          setChoosing(false);
          setPoint(next);
        }}
      />
      <ConfirmDialog
        open={confirming()}
        title="Confirm"
        confirm="Confirm"
        onConfirm={apply}
        onClose={() => setConfirming(false)}
      >
        <Show when={picked.assets().some(hasGps)}>
          <p class="mb-3 rounded-lg bg-amber-400/15 px-3 py-2 text-amber-700 dark:text-amber-300">
            Some of the selected assets already have a location
          </p>
        </Show>
        <p>Update the location of {picked.count()} selected assets with:</p>
        <p>- Latitude: {point()?.lat}</p>
        <p>- Longitude: {point()?.lon}</p>
      </ConfirmDialog>
    </>
  );
}
