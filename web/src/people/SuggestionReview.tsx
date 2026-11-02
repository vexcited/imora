import { dynamic } from "@solidjs/web";
import { createEffect, createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconCalendar from "~icons/tabler/calendar";
import IconCamera from "~icons/tabler/camera";
import IconCheck from "~icons/tabler/check";
import IconChevronDown from "~icons/tabler/chevron-down";
import IconChevronLeft from "~icons/tabler/chevron-left";
import IconChevronRight from "~icons/tabler/chevron-right";
import IconExternalLink from "~icons/tabler/external-link";
import IconKeyboard from "~icons/tabler/keyboard";
import IconLibrary from "~icons/tabler/library-photo";
import IconMapPin from "~icons/tabler/map-pin";
import IconPhoto from "~icons/tabler/photo";
import IconX from "~icons/tabler/x";

import { type Album, albums } from "../albums/api";
import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { type Asset, assets, personThumbnailUrl } from "../viewer/api";
import { formatBytes, formatDay, formatExposure, formatTime, takenAt } from "../viewer/format";
import { displayName, people, type Person, type Suggestion } from "./api";
import { PersonAvatar } from "./PersonPicker";

const DETAILS_KEY = "imora.faceReview.details";
// faces left in the buffer before the next ones are fetched.
const PREFETCH = 3;

const readDetails = () => {
  try {
    return localStorage.getItem(DETAILS_KEY) === "1";
  } catch {
    return false;
  }
};

const SHORTCUTS: [string, string][] = [
  ["S", "Same person"],
  ["D", "Not this person"],
  ["I", "Skip"],
  ["← →", "Previous or next face"],
  ["M", "Show or hide the details"],
  ["O", "Open the photo"],
  ["?", "Show or hide these shortcuts"],
];

/** the photo as a background zoomed onto the face, with a little room around it. */
const faceCrop = (face: Suggestion) => {
  const { imageWidth: width, imageHeight: height } = face;
  const side = Math.max(face.boundingBoxX2 - face.boundingBoxX1, face.boundingBoxY2 - face.boundingBoxY1) * 1.5;
  const [w, h] = [Math.min(1, side / width), Math.min(1, side / height)];
  const cx = (face.boundingBoxX1 + face.boundingBoxX2) / 2 / width;
  const cy = (face.boundingBoxY1 + face.boundingBoxY2) / 2 / height;
  const position = (centre: number, size: number) => (size >= 1 ? 50 : ((centre - size / 2) / (1 - size)) * 100);
  return {
    "background-image": `url(${previewUrl(face.assetId)})`,
    "background-size": `${100 / w}% ${100 / h}%`,
    "background-position": `${Math.min(100, Math.max(0, position(cx, w)))}% ${Math.min(100, Math.max(0, position(cy, h)))}%`,
  };
};

const previewUrl = (assetId: string) => `/api/assets/${assetId}/thumbnail?size=preview`;
const photoUrl = (assetId: string) => `/photos/${assetId}`;

/** the face's box over the photo, in percents. */
const highlight = (face: Suggestion) => ({
  left: `${(face.boundingBoxX1 / face.imageWidth) * 100}%`,
  top: `${(face.boundingBoxY1 / face.imageHeight) * 100}%`,
  width: `${((face.boundingBoxX2 - face.boundingBoxX1) / face.imageWidth) * 100}%`,
  height: `${((face.boundingBoxY2 - face.boundingBoxY1) / face.imageHeight) * 100}%`,
});

/** the day the suggestion carries, read in utc so it does not move with the reviewer's zone. */
const shortDay = (date: string) =>
  new Date(date).toLocaleDateString(void 0, { month: "short", day: "numeric", year: "numeric", timeZone: "UTC" });

function Keycap(props: { label: string }) {
  return (
    <kbd class="hidden rounded-md bg-black/8 px-1.5 font-sans text-[11px] font-medium sm:inline dark:bg-white/12">
      {props.label}
    </kbd>
  );
}

function Row(props: { icon: typeof IconCalendar; title: string; lines: (string | null | undefined)[] }) {
  const Icon = dynamic(() => props.icon);
  return (
    <div class="flex gap-3 py-2.5">
      <Icon class="mt-0.5 size-4.5 shrink-0 muted" />
      <div class="min-w-0">
        <p class="break-words text-sm">{props.title}</p>
        <For each={props.lines.filter(Boolean) as string[]}>
          {(line) => <p class="break-words text-xs muted">{line}</p>}
        </For>
      </div>
    </div>
  );
}

// the details of a photo stay the same while the review goes back and forth.
const loaded = new Map<string, Promise<[Asset, Album[]]>>();
const loadDetails = (id: string) => {
  let pending = loaded.get(id);
  if (!pending) {
    pending = Promise.all([assets.get(id), albums.list({ assetId: id }).catch(() => [] as Album[])]);
    pending.catch(() => loaded.delete(id));
    loaded.set(id, pending);
  }
  return pending;
};

/** read only on purpose: editing from here would open a dialog over the review, or leave the page under it. */
function SuggestionDetails(props: { assetId: string }) {
  const [asset, setAsset] = createSignal<Asset>();
  const [inAlbums, setInAlbums] = createSignal<Album[]>([]);
  const [failed, setFailed] = createSignal(false);

  createEffect(
    () => props.assetId,
    (id) => {
      setAsset(void 0);
      setInAlbums([]);
      setFailed(false);
      loadDetails(id).then(
        ([found, list]) => {
          if (untrack(() => props.assetId) !== id) return;
          setAsset(found);
          setInAlbums(list);
        },
        () => setFailed(true),
      );
    },
  );

  const exif = () => asset()?.exifInfo;
  const size = () => {
    const width = exif()?.exifImageWidth;
    const height = exif()?.exifImageHeight;
    return width && height ? `${((width * height) / 1e6).toFixed(1)} MP · ${width} × ${height}` : null;
  };
  const place = () => [exif()?.city, exif()?.state, exif()?.country].filter(Boolean) as string[];
  const camera = () => [exif()?.make, exif()?.model].filter(Boolean).join(" ");
  const settings = () => {
    const e = exif();
    if (!e) return null;
    const parts = [
      e.fNumber ? `ƒ/${Number(e.fNumber).toFixed(1).replace(/\.0$/, "")}` : null,
      formatExposure(e.exposureTime),
      e.focalLength ? `${Math.round(Number(e.focalLength))} mm` : null,
      e.iso ? `ISO ${e.iso}` : null,
    ].filter(Boolean);
    return parts.length ? parts.join(" · ") : null;
  };
  // only named people say who else is there, the others are counted.
  const named = () => (asset()?.people ?? []).filter((person) => person.name.trim() && !person.isHidden);
  const unnamed = () => (asset()?.people ?? []).filter((person) => !person.name.trim()).length;

  return (
    <div class="rounded-2xl bg-well px-4 py-1.5 dark:bg-panel-raised">
      <Show
        when={asset()}
        fallback={
          <Show
            when={!failed()}
            fallback={<p class="py-3 text-sm muted">The details of this photo can't be loaded.</p>}
          >
            <div class="grid h-24 place-items-center">
              <Spinner />
            </div>
          </Show>
        }
      >
        {(current) => {
          const when = () => takenAt(current());
          return (
            <div class="divide-y divide-hairline dark:divide-hairline-dark">
              <Row
                icon={IconCalendar}
                title={formatDay(when().wall)}
                lines={[`${formatTime(when().wall)} · ${when().zone}`]}
              />
              <Row
                icon={IconPhoto}
                title={current().originalFileName ?? "Photo"}
                lines={[size(), formatBytes(exif()?.fileSizeInByte ?? null)]}
              />
              <Show when={place().length}>
                <Row icon={IconMapPin} title={place()[0]} lines={[place().slice(1).join(", ")]} />
              </Show>
              <Show when={camera() || settings()}>
                <Row icon={IconCamera} title={camera() || "Camera"} lines={[settings()]} />
              </Show>
              <Show when={inAlbums().length}>
                <Row
                  icon={IconLibrary}
                  title={inAlbums()
                    .map((album) => album.albumName || "Untitled")
                    .join(", ")}
                  lines={[]}
                />
              </Show>
              <Show when={named().length || unnamed()}>
                <div class="py-2.5">
                  <p class="pb-1.5 text-xs muted">Also in this photo</p>
                  <div class="flex flex-wrap items-center gap-1.5">
                    <For each={named()} keyed={(person) => person.id}>
                      {(person) => (
                        <span class="flex items-center gap-1.5 rounded-full bg-card py-0.5 pl-0.5 pr-2.5 text-xs dark:bg-panel">
                          <img
                            class="size-5 rounded-full bg-well object-cover dark:bg-panel-raised"
                            src={personThumbnailUrl(person().id, person().updatedAt)}
                            alt=""
                            loading="lazy"
                          />
                          {person().name}
                        </span>
                      )}
                    </For>
                    <Show when={unnamed()}>
                      <span class="text-xs muted">
                        {named().length ? "and " : ""}
                        {unnamed()} unnamed {unnamed() === 1 ? "face" : "faces"}
                      </span>
                    </Show>
                  </div>
                </div>
              </Show>
            </div>
          );
        }}
      </Show>
    </div>
  );
}

/** "is this Carol?", one suggested face at a time, shown in its photo. */
export default function SuggestionReview(props: {
  person: Person;
  open: boolean;
  onClose: () => void;
  onResolved: (confirmed: boolean) => void;
}) {
  // the buffer and the position, mirrored into signals that only render them.
  let list: Suggestion[] = [];
  let at = 0;
  // faces resolved here that the server may still list for a moment.
  const acted = new Set<string>();
  const [items, setItems] = createSignal<Suggestion[]>();
  const [index, setIndex] = createSignal(0);
  const [total, setTotal] = createSignal(0);
  const [busy, setBusy] = createSignal(false);
  const [details, setDetails] = createSignal(readDetails());
  const [shortcuts, setShortcuts] = createSignal(false);

  const sync = () => {
    setItems([...list]);
    setIndex(at);
  };

  // always the first page: resolved faces leave it, so later pages would skip some.
  const fetchHead = async () => {
    const response = await people.suggestions(
      untrack(() => props.person.id),
      1,
      30,
    );
    const known = new Set(list.map((face) => face.assetFaceId));
    list = [...list, ...response.items.filter((face) => !known.has(face.assetFaceId) && !acted.has(face.assetFaceId))];
    setTotal(response.total);
  };

  const topUp = async () => {
    if (list.length - at > PREFETCH) return;
    await fetchHead().catch(() => void 0);
  };

  // a plain flag next to the signal, a second key press can come before the signal's write applies.
  let working = false;

  const step = (delta: number) => {
    if (working) return;
    const next = at + delta;
    if (next < 0 || next >= list.length) return;
    at = next;
    sync();
    void topUp().then(sync);
  };

  const act = async (action: "confirm" | "reject" | "ignore") => {
    const face = list[at];
    if (!face || working) return;
    working = true;
    setBusy(true);
    try {
      await people.resolve(props.person.id, face.assetFaceId, action);
      props.onResolved(action === "confirm");
    } catch {
      // gallery also suggests faces on photos the viewer cannot change, those are skipped.
      toast("This one can't be changed from your account, skipped");
    }
    acted.add(face.assetFaceId);
    list = list.filter((item) => item !== face);
    setTotal((n) => Math.max(0, n - 1));
    await topUp();
    at = Math.max(0, Math.min(at, list.length - 1));
    sync();
    working = false;
    setBusy(false);
  };

  const toggleDetails = () => {
    const next = !details();
    setDetails(next);
    try {
      localStorage.setItem(DETAILS_KEY, next ? "1" : "0");
    } catch {
      // private windows can refuse storage, the choice then lasts until the page closes.
    }
  };

  const openPhoto = () => {
    const face = list[at];
    if (face) window.open(photoUrl(face.assetId), "_blank", "noopener");
  };

  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      list = [];
      at = 0;
      acted.clear();
      setItems(void 0);
      setShortcuts(false);
      fetchHead().then(sync, () => {
        setItems([]);
        toast("The suggestions can't be loaded");
      });
    },
  );

  // letters judge the face, arrows move through the queue, as in the viewer and the duplicates page.
  onSettled(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!props.open || !items() || event.metaKey || event.ctrlKey || event.altKey) return;
      if ((event.target as HTMLElement | null)?.closest("input, textarea, select")) return;
      const key = event.key.toLowerCase();
      if (event.key === "ArrowLeft") step(-1);
      else if (event.key === "ArrowRight") step(1);
      else if (key === "s") void act("confirm");
      else if (key === "d") void act("reject");
      else if (key === "i") void act("ignore");
      else if (key === "m") toggleDetails();
      else if (key === "o") openPhoto();
      else if (event.key === "?") setShortcuts((shown) => !shown);
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const current = () => items()?.[index()];

  return (
    <Dialog open={props.open} title={`Is this ${displayName(props.person)}?`} wide onClose={props.onClose}>
      <Show
        when={items()}
        fallback={
          <div class="grid h-72 place-items-center">
            <Spinner />
          </div>
        }
      >
        <Show
          when={current()}
          keyed
          fallback={
            <div class="flex flex-col items-center gap-3 py-10 text-center">
              <IconCheck class="size-10 text-grape dark:text-wisteria" />
              <p class="text-[15px] muted">Nothing left to review.</p>
            </div>
          }
        >
          {(face) => (
            <div class="flex flex-col gap-4 pb-2">
              <div
                class={[
                  "flex flex-col gap-4",
                  { "lg:grid lg:grid-cols-[minmax(0,1fr)_16rem] lg:items-start lg:gap-5": details() },
                ]}
              >
                <div class="flex min-w-0 flex-col gap-3">
                  <div class="relative flex items-center justify-center">
                    <p class="text-[13px] muted" aria-live="polite">
                      {index() + 1} of {Math.max(total(), items()!.length)}
                    </p>
                    <button
                      class="btn-quiet absolute right-0 hidden size-8 px-0 sm:inline-flex"
                      aria-label="Keyboard shortcuts"
                      aria-pressed={shortcuts() ? "true" : "false"}
                      onClick={() => setShortcuts((shown) => !shown)}
                    >
                      <IconKeyboard class="size-4.5" />
                    </button>
                  </div>
                  <Show when={shortcuts()}>
                    <div class="grid grid-cols-[auto_1fr] items-center gap-x-3 gap-y-1.5 rounded-2xl bg-well px-4 py-3 text-[13px] dark:bg-panel-raised">
                      <For each={SHORTCUTS}>
                        {([keys, label]) => (
                          <>
                            <kbd class="justify-self-start rounded-md bg-black/8 px-1.5 font-sans text-[11px] font-medium dark:bg-white/12">
                              {keys}
                            </kbd>
                            <span>{label}</span>
                          </>
                        )}
                      </For>
                    </div>
                  </Show>

                  <div class="relative mx-auto w-fit overflow-hidden rounded-2xl bg-well dark:bg-panel-raised">
                    <img
                      class="block max-h-[max(10rem,min(40vh,calc(100dvh-32rem)))] w-auto sm:max-h-[max(12rem,min(55vh,calc(100dvh-28rem)))]"
                      src={previewUrl(face.assetId)}
                      alt="The suggested face in its photo"
                    />
                    <span
                      class="pointer-events-none absolute rounded-lg border-2 border-white shadow-[0_0_0_9999px_rgba(0,0,0,0.45)]"
                      style={highlight(face)}
                    />
                  </div>

                  <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
                    <Show when={face.fileCreatedAt}>
                      {(date) => <span class="font-medium">{shortDay(date())}</span>}
                    </Show>
                    <button
                      class="btn-quiet gap-1.5 px-2"
                      aria-expanded={details() ? "true" : "false"}
                      onClick={toggleDetails}
                    >
                      Details
                      <IconChevronDown class={["size-4 transition", { "rotate-180": details() }]} />
                      <Keycap label="M" />
                    </button>
                    <span class="flex-1" />
                    <a
                      class="btn-quiet gap-1.5 px-2"
                      href={photoUrl(face.assetId)}
                      target="_blank"
                      rel="noopener noreferrer"
                    >
                      <IconExternalLink class="size-4" />
                      Open photo
                      <Keycap label="O" />
                    </a>
                  </div>

                  <div class="flex items-center justify-center gap-4">
                    <PersonAvatar person={props.person} size={80} />
                    <span class="text-2xl muted">≈</span>
                    <span
                      class="size-20 rounded-full bg-well bg-no-repeat dark:bg-panel-raised"
                      role="img"
                      aria-label="Suggested face"
                      style={faceCrop(face)}
                    />
                  </div>
                </div>

                {/* beside the photo on wide screens, under the faces otherwise so they stay in view. */}
                <Show when={details()}>
                  <SuggestionDetails assetId={face.assetId} />
                </Show>
              </div>

              <div class="flex items-center justify-between gap-2">
                <button
                  class="btn-quiet size-10 shrink-0 px-0"
                  aria-label="Previous face"
                  disabled={busy() || index() === 0}
                  onClick={() => step(-1)}
                >
                  <IconChevronLeft class="size-5" />
                </button>
                <div class="flex min-w-0 flex-1 flex-col gap-2 sm:flex-none sm:flex-row">
                  <button class="btn-secondary py-2" disabled={busy()} onClick={() => act("reject")}>
                    <IconX class="size-4.5" />
                    No
                    <Keycap label="D" />
                  </button>
                  <button class="btn-quiet py-2" disabled={busy()} onClick={() => act("ignore")}>
                    Skip
                    <Keycap label="I" />
                  </button>
                  <button class="btn-primary py-2" disabled={busy()} onClick={() => act("confirm")}>
                    <IconCheck class="size-4.5" />
                    Yes
                    <Keycap label="S" />
                  </button>
                </div>
                <button
                  class="btn-quiet size-10 shrink-0 px-0"
                  aria-label="Next face"
                  disabled={busy() || index() >= items()!.length - 1}
                  onClick={() => step(1)}
                >
                  <IconChevronRight class="size-5" />
                </button>
              </div>
            </div>
          )}
        </Show>
      </Show>
    </Dialog>
  );
}
