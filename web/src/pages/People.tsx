import { Title } from "@solidjs/meta";
import { useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconCheck from "~icons/tabler/check";
import IconCheckbox from "~icons/tabler/checkbox";
import IconEye from "~icons/tabler/eye";
import IconEyeOff from "~icons/tabler/eye-off";
import IconFilter from "~icons/tabler/filter";
import IconHeart from "~icons/tabler/heart-filled";
import IconPaw from "~icons/tabler/paw";
import IconSearch from "~icons/tabler/search";
import IconShare from "~icons/tabler/share";
import IconTrash from "~icons/tabler/trash";
import IconUsers from "~icons/tabler/users";

import type { UserSummary } from "../albums/api";
import type { User } from "../api";
import Alert from "../components/Alert";
import ConfirmDialog from "../components/ConfirmDialog";
import SelectionBar from "../components/SelectionBar";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { displayName, people, personThumbnail, type PeopleFilter, type Person } from "../people/api";
import PeopleFilterDialog, { hasFilter } from "../people/PeopleFilterDialog";
import SharePeopleDialog from "../people/SharePeopleDialog";
import { groupMembers } from "../people/sharing";
import { getMe } from "../queries";

type Filter = "all" | "person" | "pet";
const PAGE = 100;

// the filters live in the url like upstream's, so a link can open them.
const FILTER_KEYS = ["sharedById", "sharedWithId", "isFavorite"] as const;
const readFilter = (search: URLSearchParams): PeopleFilter => ({
  sharedById: search.get("sharedById") || void 0,
  sharedWithId: search.get("sharedWithId") || void 0,
  isFavorite: search.get("isFavorite") === "true" || void 0,
});

function PersonCard(props: {
  person: Person;
  managing: boolean;
  selecting: boolean;
  selected: boolean;
  onToggleHidden: (person: Person) => void;
  onToggleSelected: (person: Person) => void;
}) {
  const [failed, setFailed] = createSignal(false);
  const broken = () => failed() || !props.person.thumbnailPath;
  const inner = (
    <>
      <span class="relative block aspect-square overflow-hidden rounded-full bg-well ring-1 ring-black/5 transition group-hover:ring-4 group-hover:ring-amethyst/30 dark:(bg-panel-raised ring-white/8)">
        <Show
          when={!broken()}
          fallback={
            <span class="grid size-full place-items-center text-4xl font-semibold text-grape dark:text-wisteria">
              {(props.person.name || "?").slice(0, 1).toUpperCase()}
            </span>
          }
        >
          <img
            class={["size-full object-cover transition", { "opacity-35 grayscale": props.person.isHidden }]}
            src={personThumbnail(props.person)}
            alt=""
            loading="lazy"
            onError={() => setFailed(true)}
          />
        </Show>
        <Show when={props.selecting}>
          <span
            class={[
              "absolute inset-0 grid place-items-center rounded-full text-white transition",
              props.selected
                ? "bg-grape/35 ring-4 ring-inset ring-grape dark:(bg-wisteria/30 ring-wisteria)"
                : "group-hover:bg-black/15",
            ]}
          >
            <Show when={props.selected}>
              <IconCheck class="size-8" />
            </Show>
          </span>
        </Show>
        <Show when={props.managing}>
          <span class="absolute inset-0 grid place-items-center bg-black/25 text-white opacity-0 transition group-hover:opacity-100">
            <Show when={props.person.isHidden} fallback={<IconEyeOff class="size-7" />}>
              <IconEye class="size-7" />
            </Show>
          </span>
        </Show>
      </span>
      <span class="flex items-center justify-center gap-1 pt-2.5 text-center">
        <Show when={props.person.isFavorite}>
          <IconHeart class="size-3.5 shrink-0 text-amethyst" />
        </Show>
        <Show when={props.person.type === "pet"}>
          <IconPaw class="size-3.5 shrink-0 muted" />
        </Show>
        <Show when={props.person.sharedBy?.length || props.person.sharedWith?.length}>
          <IconUsers class="size-3.5 shrink-0 muted" aria-label="Shared" />
        </Show>
        <span class={["truncate text-[15px] font-medium", { muted: !props.person.name }]}>
          {displayName(props.person)}
        </span>
      </span>
      <Show when={props.person.numberOfAssets}>
        <span class="block text-center text-[12px] muted">
          {props.person.numberOfAssets} {props.person.numberOfAssets === 1 ? "photo" : "photos"}
        </span>
      </Show>
    </>
  );
  return (
    <Show
      when={props.managing}
      fallback={
        <Show
          when={props.selecting}
          fallback={
            <a class="group block min-w-0" href={`/people/${props.person.id}`}>
              {inner}
            </a>
          }
        >
          <button
            class="group block min-w-0 cursor-pointer text-left"
            aria-pressed={props.selected ? "true" : "false"}
            aria-label={`Select ${displayName(props.person)}`}
            onClick={() => props.onToggleSelected(props.person)}
          >
            {inner}
          </button>
        </Show>
      }
    >
      <button
        class="group block min-w-0 cursor-pointer text-left"
        aria-pressed={props.person.isHidden ? "false" : "true"}
        aria-label={`${props.person.isHidden ? "Show" : "Hide"} ${displayName(props.person)}`}
        onClick={() => props.onToggleHidden(props.person)}
      >
        {inner}
      </button>
    </Show>
  );
}

export default function People() {
  const [list, setList] = createSignal<Person[]>();
  const [total, setTotal] = createSignal(0);
  const [hidden, setHidden] = createSignal(0);
  const [page, setPage] = createSignal(1);
  const [hasMore, setHasMore] = createSignal(false);
  const [loading, setLoading] = createSignal(false);
  const [filter, setFilter] = createSignal<Filter>("all");
  const navigate = useNavigate();
  // gallery's `/people/manage` page is this page in its show and hide mode.
  const [managing, setManaging] = createSignal(window.location.pathname === "/people/manage");
  const [query, setQuery] = createSignal("");
  const [results, setResults] = createSignal<Person[]>();
  const [error, setError] = createSignal<string>();
  const [selecting, setSelecting] = createSignal(false);
  const [selected, setSelected] = createSignal(new Map<string, Person>());
  const [shared, setShared] = createSignal<PeopleFilter>(readFilter(new URLSearchParams(window.location.search)));
  const [me, setMe] = createSignal<User>();
  const [members, setMembers] = createSignal<UserSummary[]>([]);
  const [filtering, setFiltering] = createSignal(false);
  const [sharing, setSharing] = createSignal<"selected" | "everyone">();
  const [deleting, setDeleting] = createSignal(false);
  let sentinel!: HTMLDivElement;

  onSettled(() => {
    void getMe().then(async (user) => {
      if (!user) return;
      setMe(user);
      setMembers(await groupMembers(user).catch(() => []));
    });
  });

  const load = async (next: number, current: Filter, withHidden: boolean, filter: PeopleFilter) => {
    setLoading(true);
    try {
      const type = current === "all" ? void 0 : current;
      const response = await people.list({ withHidden, type, page: next, size: PAGE, ...filter });
      setTotal(response.total);
      setHidden(response.hidden);
      setHasMore(!!response.hasNextPage);
      setPage(next);
      setList((current) => (next === 1 ? response.people : [...(current ?? []), ...response.people]));
    } catch (error) {
      setError((error as Error).message);
    } finally {
      setLoading(false);
    }
  };

  // the list restarts whenever a filter or the hidden people toggle changes.
  createEffect(
    () => [filter(), managing() || selecting(), shared()] as const,
    ([current, withHidden, filters]) => {
      setList(undefined);
      void load(1, current, withHidden, filters);
    },
  );

  const path = (manage: boolean, filters: PeopleFilter) => {
    const search = new URLSearchParams();
    for (const key of FILTER_KEYS) if (filters[key] !== void 0) search.set(key, String(filters[key]));
    return `${manage ? "/people/manage" : "/people"}${search.size ? `?${search}` : ""}`;
  };

  let searchTimer: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    () => query().trim(),
    (text) => {
      clearTimeout(searchTimer);
      if (!text) return void setResults(undefined);
      searchTimer = setTimeout(() => {
        people
          .search(text, true)
          .then(setResults)
          .catch(() => setResults([]));
      }, 200);
    },
  );

  onSettled(() => {
    const observer = new IntersectionObserver(([entry]) => {
      if (entry.isIntersecting && hasMore() && !loading() && !query().trim())
        void load(page() + 1, filter(), managing() || selecting(), shared());
    });
    observer.observe(sentinel);
    return () => {
      observer.disconnect();
      clearTimeout(searchTimer);
    };
  });

  const toggleHidden = async (person: Person) => {
    try {
      const updated = await people.update(person.id, { isHidden: !person.isHidden });
      const apply = (list: Person[] | undefined) =>
        list?.map((p) => (p.id === person.id ? { ...p, isHidden: updated.isHidden } : p));
      setList(apply);
      setResults(apply);
      setHidden((n) => n + (updated.isHidden ? 1 : -1));
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const toggleSelected = (person: Person) =>
    setSelected((current) => {
      const next = new Map(current);
      if (next.has(person.id)) next.delete(person.id);
      else next.set(person.id, person);
      return next;
    });

  const picked = () => [...selected().values()];

  const setHiddenFor = async (isHidden: boolean) => {
    const targets = picked().filter((person) => person.isHidden !== isHidden);
    try {
      const response = await people.updateAll(targets.map((person) => ({ id: person.id, isHidden })));
      const done = new Set(response.filter((item) => item.success).map((item) => item.id));
      const apply = (list: Person[] | undefined) => list?.map((p) => (done.has(p.id) ? { ...p, isHidden } : p));
      setList(apply);
      setResults(apply);
      setHidden((n) => n + (isHidden ? done.size : -done.size));
      setSelected(new Map());
      toast(`${isHidden ? "Hid" : "Showed"} ${done.size} ${done.size === 1 ? "person" : "people"}`);
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const remove = async () => {
    const ids = picked().map((person) => person.id);
    try {
      await people.remove(ids);
      const gone = new Set(ids);
      const apply = (list: Person[] | undefined) => list?.filter((p) => !gone.has(p.id));
      setList(apply);
      setResults(apply);
      setTotal((n) => Math.max(0, n - ids.length));
      setSelected(new Map());
      toast(`Deleted ${ids.length} ${ids.length === 1 ? "person" : "people"}`);
    } catch (error) {
      toast((error as Error).message);
    } finally {
      setDeleting(false);
    }
  };

  const shown = createMemo(() => (query().trim() ? results() : list()));

  return (
    <div class="mx-auto flex max-w-6xl flex-col gap-7">
      <Title>People · Imora</Title>
      <div class="flex flex-wrap items-end justify-between gap-4 px-1">
        <div>
          <h1 class="display text-4xl">People</h1>
          <Show when={list()}>
            <p class="pt-1 text-[15px] muted">
              {total()} {total() === 1 ? "person" : "people"}
              {hidden() ? ` · ${hidden()} hidden` : ""}
            </p>
          </Show>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <button
            class={["btn-secondary relative size-11 px-0", { "text-grape dark:text-wisteria": hasFilter(shared()) }]}
            aria-label="Filter people"
            onClick={() => setFiltering(true)}
          >
            <IconFilter class="size-4.5" />
            <Show when={hasFilter(shared())}>
              <span class="absolute right-2.5 top-2.5 size-2 rounded-full bg-grape dark:bg-wisteria" />
            </Show>
          </button>
          <Show when={members().length && !selecting() && !managing()}>
            <button class="btn-secondary py-2.5" onClick={() => setSharing("everyone")}>
              <IconShare class="size-4.5" />
              Share all
            </button>
          </Show>
          <Show when={!managing()}>
            <button
              class={selecting() ? "btn-primary py-2.5" : "btn-secondary py-2.5"}
              aria-pressed={selecting() ? "true" : "false"}
              onClick={() => {
                setSelected(new Map());
                setSelecting(!selecting());
              }}
            >
              <IconCheckbox class="size-4.5" />
              {selecting() ? "Done" : "Select"}
            </button>
          </Show>
          <Show when={!selecting()}>
            <button
              class={managing() ? "btn-primary py-2.5" : "btn-secondary py-2.5"}
              aria-pressed={managing() ? "true" : "false"}
              onClick={() => {
                const next = !managing();
                setManaging(next);
                navigate(path(next, shared()), { replace: true });
              }}
            >
              <IconEyeOff class="size-4.5" />
              {managing() ? "Done" : "Show and hide people"}
            </button>
          </Show>
        </div>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex rounded-full bg-well p-1 dark:bg-panel-raised" role="tablist">
          <For
            each={
              [
                ["all", "All"],
                ["person", "People"],
                ["pet", "Pets"],
              ] as const
            }
          >
            {([value, label]) => (
              <button
                role="tab"
                aria-selected={filter() === value ? "true" : "false"}
                class={[
                  "rounded-full px-4 py-1.5 text-[13px] font-medium transition",
                  filter() === value ? "bg-card shadow-sm dark:bg-panel" : "muted hover:text-ink dark:hover:text-snow",
                ]}
                onClick={() => setFilter(value)}
              >
                {label}
              </button>
            )}
          </For>
        </div>
        <label class="relative w-full sm:w-72">
          <IconSearch class="pointer-events-none absolute left-3.5 top-1/2 size-4.5 -translate-y-1/2 muted" />
          <input
            class="field rounded-full py-2 pl-10 text-sm"
            type="search"
            placeholder="Search people"
            aria-label="Search people"
            value={query()}
            onInput={(event) => setQuery(event.currentTarget.value)}
          />
        </label>
      </div>

      <Show when={managing()}>
        <p class="-mt-3 px-1 text-[13px] muted">Tap someone to hide them from People, the search and the filters.</p>
      </Show>
      <Show when={selecting()}>
        <p class="-mt-3 px-1 text-[13px] muted">Tap people to share, hide or delete them together.</p>
      </Show>

      <Show when={error()}>{(message) => <Alert message={message()} />}</Show>

      <Show
        when={shown()}
        fallback={
          <div class="grid h-64 place-items-center">
            <Spinner />
          </div>
        }
      >
        {(visible) => (
          <Show
            when={visible().length > 0}
            fallback={
              <div class="flex flex-col items-center gap-3 py-24 text-center muted">
                <IconUsers class="size-12" />
                <p class="text-[15px]">
                  {query().trim()
                    ? "Nobody matches that name."
                    : hasFilter(shared())
                      ? "Nobody matches these filters."
                      : filter() === "pet"
                        ? "No pets recognised yet."
                        : "No people recognised yet."}
                </p>
              </div>
            }
          >
            <div class="grid grid-cols-3 gap-x-4 gap-y-6 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-7">
              <For each={visible()} keyed={(person) => person.id}>
                {(person) => (
                  <PersonCard
                    person={person()}
                    managing={managing()}
                    selecting={selecting()}
                    selected={selected().has(person().id)}
                    onToggleHidden={toggleHidden}
                    onToggleSelected={toggleSelected}
                  />
                )}
              </For>
            </div>
          </Show>
        )}
      </Show>
      <div ref={sentinel} class="grid h-12 place-items-center">
        <Show when={loading() && list()}>
          <Spinner />
        </Show>
      </div>

      <SelectionBar count={selected().size} onClear={() => setSelected(new Map())}>
        <Show when={members().length}>
          <button class="btn-quiet" onClick={() => setSharing("selected")}>
            <IconShare class="size-4.5" />
            Share
          </button>
        </Show>
        <Show when={picked().some((person) => !person.isHidden)}>
          <button class="btn-quiet" onClick={() => setHiddenFor(true)}>
            <IconEyeOff class="size-4.5" />
            Hide
          </button>
        </Show>
        <Show when={picked().some((person) => person.isHidden)}>
          <button class="btn-quiet" onClick={() => setHiddenFor(false)}>
            <IconEye class="size-4.5" />
            Show
          </button>
        </Show>
        <button class="btn-danger" onClick={() => setDeleting(true)}>
          <IconTrash class="size-4.5" />
          Delete
        </button>
      </SelectionBar>

      <ConfirmDialog
        open={deleting()}
        title={`Delete ${selected().size === 1 ? "this person" : `${selected().size} people`}?`}
        confirm="Delete"
        danger
        onConfirm={remove}
        onClose={() => setDeleting(false)}
      >
        Their faces stay in your photos without a name. Only your copies go, the people others share with you stay
        theirs.
      </ConfirmDialog>
      <Show when={me()}>
        {(user) => (
          <>
            <PeopleFilterDialog
              open={filtering()}
              filter={shared()}
              me={user()}
              members={members()}
              onClose={() => setFiltering(false)}
              onApply={(next) => {
                setFiltering(false);
                setShared(next);
                navigate(path(managing(), next), { replace: true });
              }}
            />
            <SharePeopleDialog
              open={!!sharing()}
              me={user()}
              people={sharing() === "selected" ? picked() : void 0}
              onClose={() => setSharing(void 0)}
              onShared={() => {
                setSelected(new Map());
                setList(void 0);
                void load(1, filter(), managing() || selecting(), shared());
              }}
            />
          </>
        )}
      </Show>
    </div>
  );
}
