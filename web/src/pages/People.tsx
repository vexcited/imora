import { Title } from "@solidjs/meta";
import { useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconEye from "~icons/tabler/eye";
import IconEyeOff from "~icons/tabler/eye-off";
import IconHeart from "~icons/tabler/heart-filled";
import IconPaw from "~icons/tabler/paw";
import IconSearch from "~icons/tabler/search";
import IconUsers from "~icons/tabler/users";

import Alert from "../components/Alert";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { displayName, people, personThumbnail, type Person } from "../people/api";

type Filter = "all" | "person" | "pet";
const PAGE = 100;

function PersonCard(props: { person: Person; managing: boolean; onToggleHidden: (person: Person) => void }) {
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
        <a class="group block min-w-0" href={`/people/${props.person.id}`}>
          {inner}
        </a>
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
  let sentinel!: HTMLDivElement;

  const load = async (next: number, current: Filter, withHidden: boolean) => {
    setLoading(true);
    try {
      const type = current === "all" ? undefined : current;
      const response = await people.list({ withHidden, type, page: next, size: PAGE });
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

  // the list restarts whenever the filter or the hidden people toggle changes.
  createEffect(
    () => [filter(), managing()] as const,
    ([current, withHidden]) => {
      setList(undefined);
      void load(1, current, withHidden);
    },
  );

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
        void load(page() + 1, filter(), managing());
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
        <button
          class={managing() ? "btn-primary py-2.5" : "btn-secondary py-2.5"}
          aria-pressed={managing() ? "true" : "false"}
          onClick={() => {
            const next = !managing();
            setManaging(next);
            navigate(next ? "/people/manage" : "/people", { replace: true });
          }}
        >
          <IconEyeOff class="size-4.5" />
          {managing() ? "Done" : "Show and hide people"}
        </button>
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
                    : filter() === "pet"
                      ? "No pets recognised yet."
                      : "No people recognised yet."}
                </p>
              </div>
            }
          >
            <div class="grid grid-cols-3 gap-x-4 gap-y-6 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-7">
              <For each={visible()} keyed={(person) => person.id}>
                {(person) => <PersonCard person={person()} managing={managing()} onToggleHidden={toggleHidden} />}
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
    </div>
  );
}
