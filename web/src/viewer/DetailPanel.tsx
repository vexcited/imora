// the side panel with what is known about an asset, owners can edit the description and date.

import { useNavigate } from "@solidjs/router";
import { dynamic } from "@solidjs/web";
import { createEffect, createMemo, createSignal, For, lazy, Loading, Show } from "solid-js";
import IconAperture from "~icons/tabler/aperture";
import IconCalendar from "~icons/tabler/calendar";
import IconCamera from "~icons/tabler/camera";
import IconLibrary from "~icons/tabler/library-photo";
import IconMapPin from "~icons/tabler/map-pin";
import IconPencil from "~icons/tabler/pencil";
import IconPhoto from "~icons/tabler/photo";
import IconStar from "~icons/tabler/star-filled";
import IconTag from "~icons/tabler/tag";
import IconVideo from "~icons/tabler/video";
import IconX from "~icons/tabler/x";

import type { Album } from "../albums/api";
import { readMapSettings } from "../map/api";
import LocationPicker from "../map/LocationPicker";
import { getFeatures } from "../queries";
import Avatar from "../components/Avatar";
import type { Asset } from "./api";
import { personThumbnailUrl } from "./api";
import {
  ageAt,
  cameraName,
  formatBytes,
  formatDay,
  formatExposure,
  formatOffset,
  OFFSETS,
  formatTime,
  takenAt,
} from "./format";
import { isDark } from "../theme";

// maplibre is large, it loads with the first details panel that shows a place.
const MapView = lazy(() => import("../map/MapView"));

function Row(props: { icon: typeof IconCalendar; title: string; lines: (string | null | undefined)[] }) {
  const lines = () => props.lines.filter(Boolean) as string[];
  const Icon = dynamic(() => props.icon);
  return (
    <div class="flex gap-4">
      <Icon class="mt-0.5 size-5 shrink-0 muted" />
      <div class="min-w-0">
        <p class="break-words text-[15px]">{props.title}</p>
        <For each={lines()}>{(line) => <p class="break-words text-[13px] muted">{line}</p>}</For>
      </div>
    </div>
  );
}

/** `2024-06-01T14:30` for a datetime-local input, from the photographer's wall clock. */
const inputValue = (wall: Date) => wall.toISOString().slice(0, 16);

/** the input's wall clock with the photo's offset, the shape `dateTimeOriginal` takes. */
function withOffset(value: string, minutes: number) {
  const sign = minutes < 0 ? "-" : "+";
  const abs = Math.abs(minutes);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${value}:00.000${sign}${pad(Math.floor(abs / 60))}:${pad(abs % 60)}`;
}

export default function DetailPanel(props: {
  asset: Asset;
  editable: boolean;
  /** hides the owner line when the viewer owns the asset. */
  meId?: string;
  albums?: Album[];
  onClose: () => void;
  onSave: (changes: {
    description?: string;
    dateTimeOriginal?: string;
    latitude?: number;
    longitude?: number;
  }) => Promise<void>;
}) {
  const navigate = useNavigate();
  const features = createMemo(() => getFeatures());
  const exif = () => props.asset.exifInfo;
  const when = createMemo(() => takenAt(props.asset));
  const taken = () => when().wall;
  const [description, setDescription] = createSignal("");
  const [editingDate, setEditingDate] = createSignal(false);
  const [picking, setPicking] = createSignal(false);
  const [date, setDate] = createSignal("");
  const [zone, setZone] = createSignal(0);
  const offsets = () => (OFFSETS.includes(when().offset) ? OFFSETS : [...OFFSETS, when().offset].sort((a, b) => a - b));

  createEffect(
    () => exif()?.description ?? "",
    (value) => {
      setDescription(value);
    },
  );

  const saveDescription = async () => {
    if (description() === (exif()?.description ?? "")) return;
    await props.onSave({ description: description() });
  };

  const saveDate = async () => {
    setEditingDate(false);
    if (!date() || (date() === inputValue(taken()) && zone() === when().offset)) return;
    await props.onSave({ dateTimeOriginal: withOffset(date(), zone()) });
  };

  const megapixels = () => {
    const width = exif()?.exifImageWidth;
    const height = exif()?.exifImageHeight;
    if (!width || !height) return null;
    return `${((width * height) / 1e6).toFixed(1)} MP · ${width} × ${height}`;
  };

  const camera = () => cameraName(exif()?.make, exif()?.model);
  const settings = () => {
    const e = exif();
    if (!e) return null;
    const parts = [
      e.fNumber ? `ƒ/${Number(e.fNumber).toFixed(1).replace(/\.0$/, "")}` : null,
      formatExposure(e.exposureTime),
      e.focalLength ? `${Number(e.focalLength).toFixed(1).replace(/\.0$/, "")} mm` : null,
      e.iso ? `ISO ${e.iso}` : null,
    ].filter(Boolean);
    return parts.length ? parts.join(" · ") : null;
  };

  const place = () => [exif()?.city, exif()?.state, exif()?.country].filter(Boolean) as string[];
  const coordinates = () => {
    const e = exif();
    return e?.latitude != null && e?.longitude != null ? { lat: e.latitude, lon: e.longitude } : null;
  };

  const people = () => (props.asset.people ?? []).filter((person) => !person.isHidden);

  return (
    <aside class="flex h-full w-full flex-col overflow-y-auto bg-card text-ink dark:(bg-panel text-snow)">
      <header class="sticky top-0 z-1 flex items-center gap-3 bg-card/90 px-5 py-3.5 backdrop-blur dark:bg-panel/90">
        <button class="btn-quiet -ml-2 size-9 px-0" aria-label="Close details" onClick={() => props.onClose()}>
          <IconX class="size-5" />
        </button>
        <h2 class="display text-lg">Details</h2>
      </header>

      <div class="flex flex-col gap-6 px-5 pb-8 pt-2">
        <Show
          when={props.editable}
          fallback={
            <Show when={exif()?.description}>
              <p class="whitespace-pre-wrap text-[15px]">{exif()!.description}</p>
            </Show>
          }
        >
          <textarea
            class="field min-h-11 resize-none px-3 py-2.5 text-sm"
            rows={2}
            placeholder="Add a description"
            value={description()}
            onInput={(event) => setDescription(event.currentTarget.value)}
            onBlur={saveDescription}
            onKeyDown={(event) => {
              event.stopPropagation();
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                event.currentTarget.blur();
              }
            }}
          />
        </Show>

        <Show when={props.asset.owner && props.asset.owner.id !== props.meId}>
          <div class="flex items-center gap-3">
            <Avatar user={props.asset.owner!} size={36} />
            <div>
              <p class="text-[13px] muted">Shared by</p>
              <p class="text-[15px]">{props.asset.owner!.name}</p>
            </div>
          </div>
        </Show>

        <Show when={people().length}>
          <section>
            <h3 class="pb-3 text-[13px] font-medium muted">People</h3>
            <div class="flex flex-wrap gap-3">
              <For each={people()} keyed={(person) => person.id}>
                {(person) => (
                  <a
                    class="flex w-18 flex-col items-center gap-1.5 rounded-xl text-center transition hover:opacity-80"
                    href={`/people/${person().id}`}
                  >
                    <Show
                      when={person().thumbnailPath}
                      fallback={
                        <span class="grid size-16 place-items-center rounded-full bg-amethyst/15 text-2xl font-semibold text-grape dark:(bg-wisteria/15 text-wisteria)">
                          {(person().name || "?").slice(0, 1).toUpperCase()}
                        </span>
                      }
                    >
                      <img
                        class="size-16 rounded-full bg-well object-cover dark:bg-panel-raised"
                        src={personThumbnailUrl(person().id, person().updatedAt)}
                        alt=""
                        loading="lazy"
                      />
                    </Show>
                    <span class="line-clamp-2 text-xs leading-tight">{person().name || "Unnamed"}</span>
                    <Show when={person().birthDate && ageAt(person().birthDate!, taken()) !== null}>
                      <span class="text-[11px] leading-none muted">Age {ageAt(person().birthDate!, taken())}</span>
                    </Show>
                  </a>
                )}
              </For>
            </div>
          </section>
        </Show>

        <section class="flex flex-col gap-5">
          <Show
            when={editingDate()}
            fallback={
              <div class="group flex items-start gap-2">
                <div class="flex-1">
                  <Row
                    icon={IconCalendar}
                    title={formatDay(taken())}
                    lines={[`${formatTime(taken())} · ${when().zone}`]}
                  />
                </div>
                <Show when={props.editable}>
                  <button
                    class="btn-quiet size-8 px-0 opacity-60 group-hover:opacity-100"
                    aria-label="Change date and time"
                    onClick={() => {
                      setDate(inputValue(taken()));
                      setZone(when().offset);
                      setEditingDate(true);
                    }}
                  >
                    <IconPencil class="size-4" />
                  </button>
                </Show>
              </div>
            }
          >
            <div class="flex flex-col gap-2">
              <input
                type="datetime-local"
                class="field py-2.5 text-sm"
                value={date()}
                onInput={(event) => setDate(event.currentTarget.value)}
                onKeyDown={(event) => {
                  event.stopPropagation();
                  if (event.key === "Enter") saveDate();
                  if (event.key === "Escape") setEditingDate(false);
                }}
              />
              <select
                class="field py-2.5 text-sm"
                aria-label="Time zone"
                value={zone()}
                onChange={(event) => setZone(Number(event.currentTarget.value))}
              >
                <For each={offsets()}>{(minutes) => <option value={minutes}>{formatOffset(minutes)}</option>}</For>
              </select>
              <div class="flex justify-end gap-2">
                <button class="btn-quiet" onClick={() => setEditingDate(false)}>
                  Cancel
                </button>
                <button class="btn-quiet font-bold" onClick={saveDate}>
                  Save
                </button>
              </div>
            </div>
          </Show>

          <Row
            icon={props.asset.type === "VIDEO" ? IconVideo : IconPhoto}
            title={props.asset.originalFileName ?? "Photo"}
            lines={[megapixels(), formatBytes(exif()?.fileSizeInByte ?? null)]}
          />

          <Show when={camera() || settings()}>
            <Row icon={IconCamera} title={camera() || "Camera"} lines={[settings()]} />
          </Show>

          <Show when={exif()?.lensModel}>
            <Row icon={IconAperture} title={exif()!.lensModel!} lines={[]} />
          </Show>

          <Show when={props.editable && !coordinates() && !place().length}>
            <button
              class="flex items-center gap-4 text-[15px] text-grape dark:text-wisteria"
              onClick={() => setPicking(true)}
            >
              <IconMapPin class="size-5 shrink-0" />
              Add a location
            </button>
          </Show>
          <Show when={place().length || coordinates()}>
            <div class="flex gap-4">
              <IconMapPin class="mt-0.5 size-5 shrink-0 muted" />
              <div class="min-w-0 flex-1">
                <p class="text-[15px]">{place()[0] ?? "Location"}</p>
                <Show when={place().length > 1}>
                  <p class="text-[13px] muted">{place().slice(1).join(", ")}</p>
                </Show>
                <Show when={coordinates()}>
                  {(point) => (
                    <a
                      class="text-[13px] text-grape hover:underline dark:text-wisteria"
                      href={`https://www.openstreetmap.org/?mlat=${point().lat}&mlon=${point().lon}#map=15/${point().lat}/${point().lon}`}
                      target="_blank"
                      rel="noreferrer"
                    >
                      {point().lat.toFixed(5)}, {point().lon.toFixed(5)}
                    </a>
                  )}
                </Show>
              </div>
              <Show when={props.editable}>
                <button
                  class="muted transition hover:text-grape"
                  aria-label="Change location"
                  onClick={() => setPicking(true)}
                >
                  <IconPencil class="size-4.5" />
                </button>
              </Show>
            </div>
          </Show>
          <Show when={props.editable}>
            <LocationPicker
              open={picking()}
              point={coordinates() ?? undefined}
              onClose={() => setPicking(false)}
              onPick={async ({ lat, lon }) => {
                setPicking(false);
                await props.onSave({ latitude: lat, longitude: lon });
              }}
            />
          </Show>

          <Show when={coordinates() && features()?.map}>
            <div class="h-90 overflow-hidden rounded-2xl">
              <Loading fallback={<div class="size-full bg-black/5 dark:bg-white/5" />}>
                <MapView
                  markers={[
                    {
                      id: props.asset.id,
                      lat: coordinates()!.lat,
                      lon: coordinates()!.lon,
                      city: exif()?.city ?? null,
                      state: exif()?.state ?? null,
                      country: exif()?.country ?? null,
                    },
                  ]}
                  center={coordinates()!}
                  zoom={12.5}
                  simplified
                  pin
                  dark={readMapSettings().allowDarkMode && isDark()}
                  onOpenInMap={() => {
                    const { lat, lon } = coordinates()!;
                    navigate(`/map#12.5/${lat}/${lon}`);
                  }}
                />
              </Loading>
            </div>
          </Show>

          <Show when={(exif()?.rating ?? 0) > 0}>
            <div class="flex items-center gap-4">
              <IconStar class="size-5 shrink-0 muted" />
              <div class="flex gap-0.5" aria-label={`Rated ${exif()!.rating} out of 5`}>
                <For each={[1, 2, 3, 4, 5]}>
                  {(star) => (
                    <IconStar
                      class={[
                        "size-4",
                        star <= exif()!.rating! ? "text-amethyst" : "text-hairline dark:text-hairline-dark",
                      ]}
                    />
                  )}
                </For>
              </div>
            </div>
          </Show>
        </section>

        <Show when={props.asset.tags?.length}>
          <section>
            <h3 class="flex items-center gap-2 pb-2.5 text-[13px] font-medium muted">
              <IconTag class="size-4" /> Tags
            </h3>
            <div class="flex flex-wrap gap-1.5">
              <For each={props.asset.tags!} keyed={(tag) => tag.id}>
                {(tag) => <span class="chip">{tag().value}</span>}
              </For>
            </div>
          </section>
        </Show>

        <Show when={props.albums?.length}>
          <section>
            <h3 class="flex items-center gap-2 pb-2.5 text-[13px] font-medium muted">
              <IconLibrary class="size-4" /> In albums
            </h3>
            <div class="flex flex-col gap-1">
              <For each={props.albums!} keyed={(album) => album.id}>
                {(album) => (
                  <a class="menu-item -mx-3" href={`/albums/${album().id}`}>
                    <Show
                      when={album().albumThumbnailAssetId}
                      fallback={<span class="size-10 shrink-0 rounded-lg bg-well dark:bg-panel-raised" />}
                    >
                      <img
                        class="size-10 shrink-0 rounded-lg object-cover"
                        src={`/api/assets/${album().albumThumbnailAssetId}/thumbnail?edited=true`}
                        alt=""
                        loading="lazy"
                      />
                    </Show>
                    <div class="min-w-0">
                      <p class="truncate">{album().albumName || "Untitled"}</p>
                      <p class="text-xs muted">
                        {album().assetCount} {album().assetCount === 1 ? "item" : "items"}
                      </p>
                    </div>
                  </a>
                )}
              </For>
            </div>
          </section>
        </Show>
      </div>
    </aside>
  );
}
