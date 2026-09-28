import { Title } from "@solidjs/meta";
import { useParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconArrowLeft from "~icons/tabler/arrow-left";
import IconCake from "~icons/tabler/cake";
import IconCheck from "~icons/tabler/check";
import IconDots from "~icons/tabler/dots";
import IconEye from "~icons/tabler/eye";
import IconEyeOff from "~icons/tabler/eye-off";
import IconHeart from "~icons/tabler/heart";
import IconHeartFilled from "~icons/tabler/heart-filled";
import IconMerge from "~icons/tabler/arrow-merge";
import IconPhoto from "~icons/tabler/photo";
import IconSparkles from "~icons/tabler/sparkles";
import IconUserMinus from "~icons/tabler/user-minus";
import IconUserCircle from "~icons/tabler/user-circle";
import IconX from "~icons/tabler/x";

import { continueUrl } from "../api";
import Alert from "../components/Alert";
import Dialog from "../components/Dialog";
import SelectionBar from "../components/SelectionBar";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import {
  age,
  displayName,
  faceThumbnail,
  people,
  type Person as PersonData,
  type PersonFace,
  type Suggestion,
} from "../people/api";
import PersonPicker, { PersonAvatar } from "../people/PersonPicker";
import { getMe } from "../queries";
import { createSelection } from "../timeline/selection";
import Timeline from "../timeline/Timeline";
import { createViewerRoute } from "../viewer/route";
import Viewer from "../viewer/Viewer";

/** the faces of a person, to pick the one shown on their portrait. */
function FeaturePicker(props: {
  person: PersonData;
  open: boolean;
  onClose: () => void;
  onPick: (face: PersonFace) => void;
}) {
  const [faces, setFaces] = createSignal<PersonFace[]>();
  const [page, setPage] = createSignal(1);
  const [more, setMore] = createSignal(false);

  const load = async (next: number) => {
    const response = await people.faces(
      untrack(() => props.person.id),
      next,
      48,
    );
    setFaces((list) => (next === 1 ? response.faces : [...(list ?? []), ...response.faces]));
    setMore(response.hasNextPage);
    setPage(next);
  };

  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      setFaces(undefined);
      void load(1);
    },
  );

  return (
    <Dialog
      open={props.open}
      title="Choose the portrait"
      wide
      onClose={props.onClose}
      footer={
        <Show when={more()}>
          <button class="btn-quiet" onClick={() => void load(page() + 1)}>
            Show more
          </button>
        </Show>
      }
    >
      <Show
        when={faces()}
        fallback={
          <div class="grid h-40 place-items-center">
            <Spinner />
          </div>
        }
      >
        <div class="grid grid-cols-4 gap-3 pb-2 sm:grid-cols-6">
          <For each={faces()!} keyed={(face) => face.id}>
            {(face) => (
              <button
                class={[
                  "relative aspect-square cursor-pointer overflow-hidden rounded-full ring-offset-2 ring-offset-card transition hover:ring-4 hover:ring-amethyst/40 dark:ring-offset-panel",
                  { "ring-4 ring-grape dark:ring-wisteria": face().isRepresentative },
                ]}
                aria-label="Use this face"
                onClick={() => props.onPick(face())}
              >
                <img
                  class="size-full bg-well object-cover dark:bg-panel-raised"
                  src={faceThumbnail(props.person.id, face().id)}
                  alt=""
                  loading="lazy"
                />
              </button>
            )}
          </For>
        </div>
      </Show>
    </Dialog>
  );
}

/** the photo as a background zoomed onto the face, with a little room around it. */
function faceCrop(face: Suggestion) {
  const { imageWidth: width, imageHeight: height } = face;
  const side = Math.max(face.boundingBoxX2 - face.boundingBoxX1, face.boundingBoxY2 - face.boundingBoxY1) * 1.5;
  const [w, h] = [Math.min(1, side / width), Math.min(1, side / height)];
  const cx = (face.boundingBoxX1 + face.boundingBoxX2) / 2 / width;
  const cy = (face.boundingBoxY1 + face.boundingBoxY2) / 2 / height;
  const position = (centre: number, size: number) => (size >= 1 ? 50 : ((centre - size / 2) / (1 - size)) * 100);
  return {
    "background-image": `url(/api/assets/${face.assetId}/thumbnail?size=preview)`,
    "background-size": `${100 / w}% ${100 / h}%`,
    "background-position": `${Math.min(100, Math.max(0, position(cx, w)))}% ${Math.min(100, Math.max(0, position(cy, h)))}%`,
  };
}

/** "is this Carol?", one suggested face at a time. */
function SuggestionReview(props: {
  person: PersonData;
  open: boolean;
  onClose: () => void;
  onResolved: (confirmed: boolean) => void;
}) {
  const [items, setItems] = createSignal<Suggestion[]>();
  const [total, setTotal] = createSignal(0);
  const [busy, setBusy] = createSignal(false);

  const load = async () => {
    const response = await people.suggestions(
      untrack(() => props.person.id),
      1,
      30,
    );
    setItems(response.items);
    setTotal(response.total);
  };

  const current = () => items()?.[0];
  const act = async (action: "confirm" | "reject" | "ignore") => {
    const face = current();
    if (!face) return;
    setBusy(true);
    try {
      await people.resolve(props.person.id, face.assetFaceId, action);
      props.onResolved(action === "confirm");
    } catch {
      // gallery also suggests faces on photos the viewer cannot change, those are skipped.
      toast("This one can't be changed from your account, skipped");
    }
    setItems((list) => list?.slice(1));
    setTotal((n) => Math.max(0, n - 1));
    setBusy(false);
    if (!items()?.length) await load().catch(() => undefined);
  };

  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      setItems(undefined);
      void load();
    },
  );

  return (
    <Dialog open={props.open} title={`Is this ${displayName(props.person)}?`} onClose={props.onClose}>
      <Show
        when={items()}
        fallback={
          <div class="grid h-56 place-items-center">
            <Spinner />
          </div>
        }
      >
        <Show
          when={current()}
          fallback={
            <div class="flex flex-col items-center gap-3 py-10 text-center">
              <IconCheck class="size-10 text-grape dark:text-wisteria" />
              <p class="text-[15px] muted">Nothing left to review.</p>
            </div>
          }
        >
          {(face) => (
            <div class="flex flex-col items-center gap-5 pb-2">
              <div class="flex items-center gap-4">
                <PersonAvatar person={props.person} size={72} />
                <span class="text-2xl muted">≈</span>
                <span
                  class="size-40 rounded-full bg-well bg-no-repeat dark:bg-panel-raised"
                  role="img"
                  aria-label="Suggested face"
                  style={faceCrop(face())}
                />
              </div>
              <p class="text-[13px] muted">
                {total()} {total() === 1 ? "suggestion" : "suggestions"} left
              </p>
              <div class="flex gap-2">
                <button class="btn-secondary py-2" disabled={busy()} onClick={() => act("reject")}>
                  <IconX class="size-4.5" />
                  No
                </button>
                <button class="btn-quiet" disabled={busy()} onClick={() => act("ignore")}>
                  Skip
                </button>
                <button class="btn-primary py-2" disabled={busy()} onClick={() => act("confirm")}>
                  <IconCheck class="size-4.5" />
                  Yes
                </button>
              </div>
            </div>
          )}
        </Show>
      </Show>
    </Dialog>
  );
}

function PersonHeader(props: {
  person: PersonData;
  /** gallery's `previousRoute`, where the back link leads. */
  back: string;
  /** a face picked as the portrait this visit, shown until gallery renders the new portrait. */
  portraitFace?: string;
  photos: number | undefined;
  suggestions: number;
  onRename: (name: string) => void;
  onBirthday: (date: string | null) => void;
  onPortrait: () => void;
  onReview: () => void;
}) {
  return (
    <div class="flex max-w-4xl flex-col gap-4 px-3 pb-6 pt-8 sm:px-7">
      <a class="btn-quiet -ml-3.5 w-fit pr-12" href={props.back}>
        <IconArrowLeft class="size-4" />
        {props.back === "/people" ? "People" : "Back"}
      </a>
      <div class="flex items-center gap-5">
        <button
          class="group relative shrink-0 cursor-pointer rounded-full"
          aria-label="Choose the portrait"
          onClick={() => props.onPortrait()}
        >
          <Show when={props.portraitFace} fallback={<PersonAvatar person={props.person} size={96} />}>
            {(face) => (
              <img
                class="size-24 rounded-full bg-well object-cover dark:bg-panel-raised"
                src={faceThumbnail(props.person.id, face())}
                alt=""
              />
            )}
          </Show>
          <span class="absolute inset-0 grid place-items-center rounded-full bg-black/35 text-white opacity-0 transition group-hover:opacity-100">
            <IconUserCircle class="size-7" />
          </span>
        </button>
        <div class="min-w-0 flex-1">
          <input
            class="display w-full bg-transparent text-4xl outline-none placeholder:text-graphite sm:text-5xl"
            value={props.person.name}
            placeholder="Add a name"
            aria-label="Name"
            onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
            onBlur={(event) =>
              event.currentTarget.value.trim() !== props.person.name && props.onRename(event.currentTarget.value.trim())
            }
          />
          <div class="flex flex-wrap items-center gap-x-4 gap-y-1 pt-1 text-[15px] muted">
            <Show when={props.photos !== undefined}>
              <span>
                {props.photos} {props.photos === 1 ? "photo" : "photos"}
              </span>
            </Show>
            <label class="flex items-center gap-1.5">
              <IconCake class="size-4" />
              <input
                class="bg-transparent outline-none"
                type="date"
                aria-label="Birthday"
                max={new Date().toISOString().slice(0, 10)}
                value={props.person.birthDate ?? ""}
                onChange={(event) => props.onBirthday(event.currentTarget.value || null)}
              />
              <Show when={props.person.birthDate}>{(date) => <span>· {age(date())} years old</span>}</Show>
            </label>
          </div>
        </div>
      </div>
      <Show when={props.suggestions > 0}>
        <button
          class="flex w-fit items-center gap-3 rounded-2xl bg-amethyst/10 px-4 py-2.5 text-left text-sm text-grape transition hover:bg-amethyst/15 dark:(bg-wisteria/10 text-wisteria)"
          onClick={() => props.onReview()}
        >
          <IconSparkles class="size-5" />
          <span>
            {props.suggestions} more {props.suggestions === 1 ? "photo" : "photos"} might be {displayName(props.person)}
            . <span class="font-semibold">Review</span>
          </span>
        </button>
      </Show>
    </div>
  );
}

export default function Person() {
  const params = useParams<{ id: string; assetId?: string }>();
  const me = createMemo(() => getMe());
  const [person, setPerson] = createSignal<PersonData>();
  const [photos, setPhotos] = createSignal<number>();
  const [suggestions, setSuggestions] = createSignal(0);
  const [error, setError] = createSignal<string>();
  const [version, setVersion] = createSignal(0);
  const [merging, setMerging] = createSignal(false);
  const [moving, setMoving] = createSignal(false);
  const [portrait, setPortrait] = createSignal(false);
  const [reviewing, setReviewing] = createSignal(false);
  const [portraitFace, setPortraitFace] = createSignal<string>();
  const picked = createSelection();
  const viewer = createViewerRoute(() => `/people/${params.id}`);
  // gallery's `?previousRoute=` for the back link, and `?action=merge` opening the merge picker.
  const linked = new URLSearchParams(window.location.search);
  const back = continueUrl(linked.get("previousRoute"), "/people");
  onSettled(() => {
    if (linked.get("action") === "merge") setMerging(true);
  });

  const load = async () => {
    try {
      const [loaded, stats] = await Promise.all([people.get(params.id), people.statistics(params.id)]);
      setPerson(loaded);
      setPhotos(stats.assets);
      people
        .suggestions(params.id, 1, 1)
        .then((response) => setSuggestions(response.total))
        .catch(() => setSuggestions(0));
    } catch (error) {
      setError((error as Error).message);
    }
  };
  onSettled(() => void load());

  const update = async (changes: Parameters<typeof people.update>[1]) => {
    try {
      setPerson(await people.update(params.id, changes));
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const refresh = async () => {
    picked.clear();
    await load();
    setVersion((v) => v + 1);
  };

  // naming someone like an existing person offers to merge them, as gallery does.
  const [sameName, setSameName] = createSignal<PersonData>();
  const rename = async (name: string) => {
    const normalized = name.trim().toLowerCase();
    if (normalized) {
      const matches = await people.search(name, true).catch(() => []);
      const twin = matches.find((p) => p.id !== params.id && p.name.trim().toLowerCase() === normalized);
      if (twin) return setSameName(twin);
    }
    await update({ name });
  };

  const merge = async (others: PersonData[]) => {
    setMerging(false);
    const results = await people.merge([params.id, ...others.map((p) => p.id)]);
    const merged = results.filter((r) => r.success).length;
    toast(merged ? `Merged ${merged} ${merged === 1 ? "person" : "people"}` : "Nothing was merged");
    await refresh();
  };

  /** the selected photos stop showing this person and show `target` instead. */
  const moveTo = async (target: PersonData) => {
    setMoving(false);
    const data = picked.ids().map((assetId) => ({ personId: params.id, assetId }));
    await people.reassign(target.id, data);
    toast(`Moved ${data.length} ${data.length === 1 ? "photo" : "photos"} to ${displayName(target)}`);
    await refresh();
  };

  const moveToNew = async (name: string) => {
    const created = await people.create(name ? { name } : {});
    await moveTo(created);
  };

  const closeMenu = () => document.getElementById("person-menu")?.hidePopover();

  return (
    <>
      <Title>{`${person() ? displayName(person()!) : "Person"} · Imora`}</Title>
      <Show when={error()}>
        {(message) => (
          <div class="mx-auto max-w-4xl px-4 pt-8">
            <Alert message={message()} />
          </div>
        )}
      </Show>
      <Show
        when={person() && me()}
        fallback={
          <Show when={!error()}>
            <div class="grid h-[60vh] place-items-center">
              <Spinner />
            </div>
          </Show>
        }
      >
        <div class="stage">
          <div class="absolute right-4 top-4 z-10 flex items-center gap-1 rounded-full border border-hairline bg-card/90 p-1 shadow-lg shadow-black/5 backdrop-blur-xl dark:(border-hairline-dark bg-panel-raised/90) sm:right-20">
            <button
              class="btn-quiet size-9 px-0"
              aria-label={person()!.isFavorite ? "Remove from favorites" : "Add to favorites"}
              aria-pressed={person()!.isFavorite ? "true" : "false"}
              onClick={() => update({ isFavorite: !person()!.isFavorite })}
            >
              <Show when={person()!.isFavorite} fallback={<IconHeart class="size-4.5" />}>
                <IconHeartFilled class="size-4.5" />
              </Show>
            </button>
            <button class="btn-quiet" onClick={() => setMerging(true)}>
              <IconMerge class="size-4.5" />
              <span class="hidden sm:inline">Merge</span>
            </button>
            <button class="btn-quiet size-9 px-0" popovertarget="person-menu" aria-label="More">
              <IconDots class="size-4.5" />
            </button>
            <div
              id="person-menu"
              popover="auto"
              class="surface w-64 border border-hairline p-2 text-ink shadow-xl shadow-black/10 dark:(border-hairline-dark text-snow shadow-black/60)"
            >
              <button class="menu-item" onClick={() => (closeMenu(), setPortrait(true))}>
                <IconUserCircle class="size-4.5 muted" />
                Choose the portrait
              </button>
              <button class="menu-item" onClick={() => (closeMenu(), update({ isHidden: !person()!.isHidden }))}>
                <Show when={person()!.isHidden} fallback={<IconEyeOff class="size-4.5 muted" />}>
                  <IconEye class="size-4.5 muted" />
                </Show>
                {person()!.isHidden ? "Show in People" : "Hide from People"}
              </button>
            </div>
          </div>

          <For each={[version()]}>
            {() => (
              <Timeline
                options={{
                  userId: me()!.id,
                  visibility: "timeline",
                  withSharedSpaces: true,
                  personIds: `person:${params.id}`,
                }}
                selection={picked.selection}
                onOpen={viewer.open}
                controller={viewer.bind}
                header={
                  <PersonHeader
                    person={person()!}
                    back={back}
                    portraitFace={portraitFace()}
                    photos={photos()}
                    suggestions={suggestions()}
                    onRename={(name) => void rename(name)}
                    onBirthday={(birthDate) => update({ birthDate })}
                    onPortrait={() => setPortrait(true)}
                    onReview={() => setReviewing(true)}
                  />
                }
                empty={
                  <div class="flex flex-col items-center gap-3 py-16 text-center muted">
                    <IconPhoto class="size-12" />
                    <p class="text-[15px]">No photos of {displayName(person()!)} on your timeline.</p>
                  </div>
                }
              />
            )}
          </For>

          <SelectionBar count={picked.count()} onClear={picked.clear}>
            <button class="btn-quiet" onClick={() => setMoving(true)}>
              <IconUserMinus class="size-4.5" />
              Not {displayName(person()!)}
            </button>
          </SelectionBar>

          <Dialog
            open={!!sameName()}
            title={`Merge with ${sameName() ? displayName(sameName()!) : ""}?`}
            onClose={() => setSameName(undefined)}
            footer={
              <>
                <button
                  class="btn-quiet"
                  onClick={async () => {
                    const twin = sameName();
                    setSameName(undefined);
                    if (twin) await update({ name: twin.name });
                  }}
                >
                  Keep separate
                </button>
                <button
                  class="btn-primary py-2"
                  onClick={() => {
                    const twin = sameName();
                    setSameName(undefined);
                    if (twin) void merge([twin]);
                  }}
                >
                  Merge
                </button>
              </>
            }
          >
            <div class="flex items-center gap-4 pb-2">
              <PersonAvatar person={person()!} size={56} />
              <PersonAvatar person={sameName() ?? person()!} size={56} />
              <p class="text-[15px] muted">
                Someone is already called {sameName() ? displayName(sameName()!) : ""}. Are they the same person?
              </p>
            </div>
          </Dialog>
          <PersonPicker
            open={merging()}
            title={`Merge into ${displayName(person()!)}`}
            multiple
            confirmLabel="Merge"
            exclude={[params.id]}
            onClose={() => setMerging(false)}
            onPick={merge}
          />
          <PersonPicker
            open={moving()}
            title="Who is it instead?"
            exclude={[params.id]}
            onClose={() => setMoving(false)}
            onPick={([target]) => moveTo(target)}
            onCreate={moveToNew}
          />
          <FeaturePicker
            person={person()!}
            open={portrait()}
            onClose={() => setPortrait(false)}
            onPick={async (face) => {
              setPortrait(false);
              try {
                setPerson(await people.setRepresentative(params.id, face.id));
                setPortraitFace(face.id);
                toast("Portrait updated");
              } catch (error) {
                toast((error as Error).message);
              }
            }}
          />
          <SuggestionReview
            person={person()!}
            open={reviewing()}
            onClose={() => {
              setReviewing(false);
              void refresh();
            }}
            onResolved={() => setSuggestions((n) => Math.max(0, n - 1))}
          />
          <Show when={params.assetId}>
            {(id) => (
              <Viewer
                id={id()}
                me={me() ?? undefined}
                {...viewer.props}
                leaves={(change) => change !== "unarchive" && change !== "unlock"}
              />
            )}
          </Show>
        </div>
      </Show>
    </>
  );
}
