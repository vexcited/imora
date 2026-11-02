import { Title } from "@solidjs/meta";
import { useParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onCleanup, onSettled, Show, untrack } from "solid-js";
import IconArrowLeft from "~icons/tabler/arrow-left";
import IconCake from "~icons/tabler/cake";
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
import IconUsers from "~icons/tabler/users";

import { continueUrl } from "../api";
import Alert from "../components/Alert";
import Dialog from "../components/Dialog";
import SelectionBar from "../components/SelectionBar";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import AccessDialog from "../people/AccessDialog";
import {
  age,
  displayName,
  faceThumbnail,
  people,
  withUpdateStrategy,
  type Person as PersonData,
  type PersonChanges,
  type PersonFace,
} from "../people/api";
import PersonPicker, { PersonAvatar } from "../people/PersonPicker";
import SuggestionReview from "../people/SuggestionReview";
import { getMe, getPreferences } from "../queries";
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

const SUGGESTIONS = 5;

/** the name, suggesting existing people while typing. picking one means the same person, so it offers a merge. */
function NameField(props: {
  person: PersonData;
  onRename: (name: string) => void;
  onPick: (person: PersonData) => void;
}) {
  const [suggestions, setSuggestions] = createSignal<PersonData[]>([]);
  const [active, setActive] = createSignal(-1);
  let input!: HTMLInputElement;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let sequence = 0;
  // blurring commits the typed name, which picking a suggestion replaces.
  let picking = false;

  const clear = () => {
    clearTimeout(timer);
    sequence++;
    setSuggestions([]);
    setActive(-1);
  };
  onCleanup(() => clearTimeout(timer));

  const search = (text: string) => {
    clear();
    const name = text.trim();
    if (!name) return;
    const current = ++sequence;
    timer = setTimeout(() => {
      people
        .search(name, true)
        .then((found) => {
          if (current !== sequence) return;
          setSuggestions(found.filter((p) => p.id !== props.person.id && p.name.trim()).slice(0, SUGGESTIONS));
        })
        .catch(() => void 0);
    }, 150);
  };

  const pick = (person: PersonData) => {
    picking = true;
    input.value = props.person.name;
    input.blur();
    props.onPick(person);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const list = suggestions();
    if (event.key === "Enter") {
      const chosen = list[active()];
      if (chosen) pick(chosen);
      else input.blur();
    } else if (list.length && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActive((active() + step + list.length) % list.length);
    } else if (list.length && event.key === "Escape") {
      event.preventDefault();
      clear();
    }
  };

  return (
    <div class="relative">
      <input
        ref={input}
        class="display w-full bg-transparent text-4xl outline-none placeholder:text-graphite sm:text-5xl"
        value={props.person.name}
        placeholder="Add a name"
        aria-label="Name"
        autocomplete="off"
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={suggestions().length ? "true" : "false"}
        aria-controls="name-suggestions"
        aria-activedescendant={active() >= 0 ? `name-suggestion-${active()}` : void 0}
        onInput={(event) => search(event.currentTarget.value)}
        onKeyDown={onKeyDown}
        onBlur={(event) => {
          clear();
          if (picking) return void (picking = false);
          const name = event.currentTarget.value.trim();
          if (name !== props.person.name) props.onRename(name);
        }}
      />
      <Show when={suggestions().length}>
        <ul
          id="name-suggestions"
          role="listbox"
          aria-label="Existing people"
          class="surface absolute inset-x-0 top-full z-20 mt-1 max-w-sm border border-hairline p-1.5 shadow-xl shadow-black/10 dark:(border-hairline-dark shadow-black/60)"
        >
          <For each={suggestions()} keyed={(person) => person.id}>
            {(person, index) => (
              <li
                id={`name-suggestion-${index()}`}
                role="option"
                aria-selected={active() === index() ? "true" : "false"}
                class={[
                  "flex cursor-pointer items-center gap-3 rounded-xl px-2 py-1.5 text-[15px] transition hover:bg-well dark:hover:bg-panel-raised",
                  { "bg-well dark:bg-panel-raised": active() === index() },
                ]}
                // keeps the focus in the input, so the click does not commit the typed name first.
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => pick(person())}
              >
                <PersonAvatar person={person()} size={32} />
                <span class="truncate">{displayName(person())}</span>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </div>
  );
}

const names = new Intl.ListFormat("en", { type: "conjunction" });

/** "Shared by Bob", "Shared with Alice" and the other owners' names for this person, upstream's aka line. */
function SharingLine(props: { person: PersonData; onAccess: () => void }) {
  const aliases = createMemo(() => {
    const owners = new Map<string, string[]>();
    for (const other of props.person.otherPeople ?? []) {
      const name = other.name.trim();
      if (!name || name === props.person.name.trim()) continue;
      const owner = props.person.sharedBy?.find((user) => user.id === other.sharedById)?.name;
      owners.set(name, [...(owners.get(name) ?? []), ...(owner ? [owner] : [])]);
    }
    return [...owners].map(([name, by]) => (by.length ? `${name} by ${names.format(by)}` : name));
  });
  const sharedBy = () => (props.person.sharedBy ?? []).map((user) => user.name);
  const sharedWith = () => (props.person.sharedWith ?? []).map((user) => user.name);
  return (
    <Show when={sharedBy().length || sharedWith().length || aliases().length}>
      <div class="flex flex-col gap-0.5 pt-1 text-[14px] muted">
        <Show when={sharedBy().length || sharedWith().length}>
          <button
            class="flex w-fit cursor-pointer items-center gap-1.5 text-left transition hover:text-ink dark:hover:text-snow"
            onClick={() => props.onAccess()}
          >
            <IconUsers class="size-4 shrink-0" />
            {[
              sharedBy().length ? `Shared by ${names.format(sharedBy())}` : "",
              sharedWith().length ? `Shared with ${names.format(sharedWith())}` : "",
            ]
              .filter(Boolean)
              .join(", ")}
          </button>
        </Show>
        <Show when={aliases().length}>
          <span>Also named {names.format(aliases())}</span>
        </Show>
      </div>
    </Show>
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
  onPick: (person: PersonData) => void;
  onBirthday: (date: string | null) => void;
  onPortrait: () => void;
  onReview: () => void;
  onAccess: () => void;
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
          <NameField person={props.person} onRename={props.onRename} onPick={props.onPick} />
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
          <SharingLine person={props.person} onAccess={props.onAccess} />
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
  const [access, setAccess] = createSignal(false);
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

  // name and birth date edits follow the update strategy preference, upstream's `withUpdateStrategy`.
  const edit = async (changes: PersonChanges) => {
    const preferences = await getPreferences();
    await update(withUpdateStrategy(changes, preferences.people.updateStrategy, me()!.id));
  };

  const refresh = async () => {
    picked.clear();
    await load();
    setVersion((v) => v + 1);
  };

  // naming someone like an existing person offers to merge them, as gallery does. `rename` is false
  // for a picked suggestion: declining then keeps the name rather than taking the other person's.
  const [sameName, setSameName] = createSignal<{ person: PersonData; rename: boolean }>();
  const rename = async (name: string) => {
    const normalized = name.trim().toLowerCase();
    if (normalized) {
      const matches = await people.search(name, true).catch(() => []);
      const twin = matches.find((p) => p.id !== params.id && p.name.trim().toLowerCase() === normalized);
      if (twin) return setSameName({ person: twin, rename: true });
    }
    await edit({ name });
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
              <button class="menu-item" onClick={() => (closeMenu(), setAccess(true))}>
                <IconUsers class="size-4.5 muted" />
                Manage access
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
                    onPick={(twin) => setSameName({ person: twin, rename: false })}
                    onBirthday={(birthDate) => edit({ birthDate })}
                    onPortrait={() => setPortrait(true)}
                    onReview={() => setReviewing(true)}
                    onAccess={() => setAccess(true)}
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
            title={`Merge with ${sameName() ? displayName(sameName()!.person) : ""}?`}
            onClose={() => setSameName(void 0)}
            footer={
              <>
                <button
                  class="btn-quiet"
                  onClick={async () => {
                    const twin = sameName();
                    setSameName(void 0);
                    if (twin?.rename) await edit({ name: twin.person.name });
                  }}
                >
                  Keep separate
                </button>
                <button
                  class="btn-primary py-2"
                  onClick={async () => {
                    const twin = sameName();
                    setSameName(void 0);
                    if (!twin) return;
                    const named = person()?.name === twin.person.name;
                    await merge([twin.person]);
                    if (!named) await edit({ name: twin.person.name });
                  }}
                >
                  Merge
                </button>
              </>
            }
          >
            <div class="flex items-center gap-4 pb-2">
              <PersonAvatar person={person()!} size={56} />
              <PersonAvatar person={sameName()?.person ?? person()!} size={56} />
              <p class="text-[15px] muted">
                Someone is already called {sameName() ? displayName(sameName()!.person) : ""}. Are they the same person?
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
          <AccessDialog
            open={access()}
            person={person()!}
            me={me()!}
            onClose={() => setAccess(false)}
            onChange={async () => {
              const loaded = await people.get(params.id);
              setPerson(loaded);
            }}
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
