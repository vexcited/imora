import { createEffect, createMemo, createSignal, For, Show, untrack } from "solid-js";
import IconCheck from "~icons/tabler/check";
import IconPlus from "~icons/tabler/plus";
import IconTrash from "~icons/tabler/trash";

import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { displayName, people, personThumbnail, type Person } from "./api";

export function PersonAvatar(props: {
  person: Pick<Person, "id" | "updatedAt" | "name" | "thumbnailPath">;
  size?: number;
}) {
  const [failed, setFailed] = createSignal(false);
  // people named without a portrait yet have no file, gallery's thumbnail job renders it.
  const broken = () => failed() || !props.person.thumbnailPath;
  const size = () => props.size ?? 40;
  return (
    <Show
      when={!broken()}
      fallback={
        <span
          class="grid shrink-0 place-items-center rounded-full bg-amethyst/15 font-semibold text-grape dark:(bg-wisteria/15 text-wisteria)"
          style={{ width: `${size()}px`, height: `${size()}px`, "font-size": `${size() * 0.4}px` }}
        >
          {(props.person.name || "?").slice(0, 1).toUpperCase()}
        </span>
      }
    >
      <img
        class="shrink-0 rounded-full bg-well object-cover dark:bg-panel-raised"
        style={{ width: `${size()}px`, height: `${size()}px` }}
        src={personThumbnail(props.person)}
        alt=""
        loading="lazy"
        onError={() => setFailed(true)}
      />
    </Show>
  );
}

/** picks one person, several with `multiple`, or names a new one when `onCreate` is given. */
export default function PersonPicker(props: {
  open: boolean;
  title: string;
  onClose: () => void;
  onPick: (picked: Person[]) => void;
  onCreate?: (name: string) => void;
  exclude?: string[];
  multiple?: boolean;
  confirmLabel?: string;
  /** a face id, own people then come nearest first. */
  closestFaceId?: string;
  /** offered first, for a face that is nobody after all. */
  onRemove?: () => void;
}) {
  const [list, setList] = createSignal<Person[]>();
  const [search, setSearch] = createSignal("");
  const [picked, setPicked] = createSignal<Person[]>([]);

  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      setSearch("");
      setPicked([]);
      setList(undefined);
      const closest = untrack(() => props.closestFaceId);
      const request = closest ? people.own({ closestAssetId: closest, size: 1000 }) : people.list({ size: 1000 });
      request.then((page) => setList(page.people)).catch(() => setList([]));
    },
  );

  const filtered = createMemo(() => {
    const query = search().trim().toLowerCase();
    const excluded = new Set(props.exclude ?? []);
    return (list() ?? []).filter(
      (person) => !excluded.has(person.id) && (!query || person.name.toLowerCase().includes(query)),
    );
  });

  const isPicked = (person: Person) => picked().some((p) => p.id === person.id);
  const choose = (person: Person) => {
    if (!props.multiple) return props.onPick([person]);
    setPicked((list) => (isPicked(person) ? list.filter((p) => p.id !== person.id) : [...list, person]));
  };

  return (
    <Dialog
      open={props.open}
      title={props.title}
      onClose={props.onClose}
      footer={
        props.multiple ? (
          <>
            <button class="btn-quiet" onClick={() => props.onClose()}>
              Cancel
            </button>
            <button class="btn-primary py-2" disabled={!picked().length} onClick={() => props.onPick(picked())}>
              {props.confirmLabel ?? "Done"}
              {picked().length ? ` (${picked().length})` : ""}
            </button>
          </>
        ) : undefined
      }
    >
      <input
        class="field mb-3"
        placeholder={props.onCreate ? "Search or name a new person" : "Search people"}
        value={search()}
        onInput={(event) => setSearch(event.currentTarget.value)}
        autofocus
      />
      <Show when={props.onRemove}>
        <button
          class="flex w-full items-center gap-3.5 rounded-2xl px-2 py-2 text-left text-danger transition hover:bg-danger/8 dark:(text-danger-dark hover:bg-danger-dark/10)"
          onClick={() => props.onRemove?.()}
        >
          <span class="tile rounded-full bg-danger/10 dark:bg-danger-dark/10">
            <IconTrash class="size-5" />
          </span>
          <span class="font-medium">Not a face</span>
        </button>
      </Show>
      <Show when={props.onCreate}>
        <button
          class="flex w-full items-center gap-3.5 rounded-2xl px-2 py-2 text-left transition hover:bg-well dark:hover:bg-panel-raised"
          onClick={() => props.onCreate?.(search().trim())}
        >
          <span class="tile rounded-full bg-amethyst/12 text-grape dark:(bg-wisteria/15 text-wisteria)">
            <IconPlus class="size-5" />
          </span>
          <span class="font-medium">{search().trim() ? `New person "${search().trim()}"` : "New person"}</span>
        </button>
      </Show>
      <Show
        when={list()}
        fallback={
          <div class="grid h-32 place-items-center">
            <Spinner />
          </div>
        }
      >
        <Show when={filtered().length} fallback={<p class="py-8 text-center text-sm muted">No people found.</p>}>
          <For each={filtered()}>
            {(person) => (
              <button
                class="flex w-full items-center gap-3.5 rounded-2xl px-2 py-2 text-left transition hover:bg-well dark:hover:bg-panel-raised"
                aria-pressed={props.multiple ? (isPicked(person) ? "true" : "false") : undefined}
                onClick={() => choose(person)}
              >
                <PersonAvatar person={person} />
                <span class="min-w-0 flex-1">
                  <span class={["block truncate font-medium", { muted: !person.name }]}>{displayName(person)}</span>
                  <Show when={person.numberOfAssets}>
                    <span class="block text-[13px] muted">
                      {person.numberOfAssets} {person.numberOfAssets === 1 ? "photo" : "photos"}
                    </span>
                  </Show>
                </span>
                <Show when={props.multiple && isPicked(person)}>
                  <span class="grid size-6 place-items-center rounded-full bg-grape text-white dark:(bg-wisteria text-ink)">
                    <IconCheck class="size-4" />
                  </span>
                </Show>
              </button>
            )}
          </For>
        </Show>
      </Show>
    </Dialog>
  );
}
