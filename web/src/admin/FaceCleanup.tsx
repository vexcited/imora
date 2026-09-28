// shared pieces of the admin face cleanup: face tiles, the person picker and the review dock.

import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import IconCheck from "~icons/tabler/check";
import IconLock from "~icons/tabler/lock";
import IconUserQuestion from "~icons/tabler/user-question";
import IconUserX from "~icons/tabler/user-x";
import IconArrowRight from "~icons/tabler/arrow-right";
import IconHome from "~icons/tabler/home";
import IconSearch from "~icons/tabler/search";

import Dialog from "../components/Dialog";
import Toggle from "../components/Toggle";
import { type Face, faceRepair, faceThumbnail, type OwnerPerson, type Resolve } from "./faceRepair";

/** what happens to a reviewed face: gallery's six face states. */
export type FaceState = "owner" | "other" | "stay" | "lock" | "detach" | "unknown";

export const STATES: Record<FaceState, { label: string; hint: string; tone: string }> = {
  owner: { label: "Move to owner", hint: "Goes to the person the scan suggests", tone: "bg-grape text-white" },
  other: { label: "Move to person", hint: "Goes to the person you pick", tone: "bg-lavender text-white" },
  stay: { label: "Keep here", hint: "Stays, the scan will not flag it again", tone: "bg-emerald-600 text-white" },
  lock: { label: "Confirm & lock", hint: "Stays and is marked as confirmed", tone: "bg-sky-600 text-white" },
  unknown: { label: "Unknown person", hint: "Moves to a new unnamed person", tone: "bg-amber-600 text-white" },
  detach: { label: "Not a face", hint: "Removed from people for good", tone: "bg-danger text-white" },
};

export const personName = (name: string | null | undefined) => (name?.trim() ? name : "Unnamed person");

/** a face crop, with its state and selection. */
export function FaceTile(props: {
  face: Face;
  state?: FaceState;
  destination?: string;
  selected: boolean;
  onToggle: (event: MouseEvent) => void;
}) {
  const date = () =>
    new Date(props.face.localDateTime).toLocaleDateString(undefined, { month: "short", year: "numeric" });
  return (
    <button
      class={[
        "group relative aspect-square overflow-hidden rounded-xl bg-fill transition dark:bg-fill-dark",
        props.selected ? "ring-3 ring-lavender ring-offset-2 ring-offset-canvas dark:ring-offset-canvas-dark" : "",
      ]}
      aria-pressed={props.selected ? "true" : "false"}
      onClick={(event) => props.onToggle(event)}
    >
      <img class="size-full object-cover" src={faceThumbnail(props.face.assetFaceId)} alt="" loading="lazy" />
      <span class="absolute left-1.5 top-1.5 rounded-full bg-black/55 px-1.5 py-0.5 text-[10px] text-white">
        {date()}
      </span>
      <Show when={props.state}>
        <span
          class={["absolute inset-x-0 bottom-0 truncate px-1.5 py-1 text-left text-[11px]", STATES[props.state!].tone]}
        >
          {props.destination ? `→ ${props.destination}` : STATES[props.state!].label}
        </span>
      </Show>
      <Show when={props.selected}>
        <span class="absolute right-1.5 top-1.5 grid size-5 place-items-center rounded-full bg-lavender text-white">
          <IconCheck class="size-3.5" />
        </span>
      </Show>
    </button>
  );
}

/** a person of `ownerId` picked from a search, or created. `lock` asks whether moved faces are confirmed. */
export function OwnerPersonPicker(props: {
  open: boolean;
  ownerId?: string;
  title: string;
  withLock?: boolean;
  exclude?: string;
  onPick: (person: { id: string; name: string }, lock: boolean) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = createSignal("");
  const [people, setPeople] = createSignal<OwnerPerson[]>([]);
  const [lock, setLock] = createSignal(true);
  const [error, setError] = createSignal("");
  let timer: ReturnType<typeof setTimeout> | undefined;

  createEffect(
    () => [props.open, props.ownerId, query()] as const,
    ([open, owner, text]) => {
      if (!open || !owner) return;
      clearTimeout(timer);
      timer = setTimeout(() => {
        faceRepair.ownerPeople(owner, text, 0).then(
          (page) => setPeople(page.people.filter((p) => p.id !== props.exclude)),
          (e: Error) => setError(e.message),
        );
      }, 250);
    },
  );

  const create = async () => {
    if (!props.ownerId || !query().trim()) return;
    try {
      const { id } = await faceRepair.createPerson(props.ownerId, query().trim());
      props.onPick({ id, name: query().trim() }, lock());
    } catch (e) {
      setError((e as Error).message);
    }
  };

  return (
    <Dialog open={props.open} title={props.title} onClose={props.onClose}>
      <div class="flex flex-col gap-3">
        <label class="relative">
          <IconSearch class="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 muted" />
          <input
            class="field pl-9"
            placeholder="Search people"
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
          />
        </label>
        <Show when={props.withLock}>
          <Toggle
            label="Confirm & lock the moved faces"
            hint="Recognition will not move them again"
            checked={lock()}
            onChange={setLock}
          />
        </Show>
        <Show when={error()}>
          <p class="text-sm text-danger">{error()}</p>
        </Show>
        <div class="max-h-80 overflow-y-auto">
          <Show when={query().trim()}>
            <button class="menu-item w-full" onClick={() => void create()}>
              Create a new person "{query().trim()}"
            </button>
          </Show>
          <For each={people()} fallback={<p class="px-3 py-4 text-sm muted">No people found.</p>}>
            {(person) => (
              <button
                class="menu-item w-full gap-3"
                onClick={() => props.onPick({ id: person.id, name: personName(person.name) }, lock())}
              >
                <span class="size-9 shrink-0 overflow-hidden rounded-full bg-fill dark:bg-fill-dark">
                  <Show when={person.thumbnailFaceId}>
                    <img class="size-full object-cover" src={faceThumbnail(person.thumbnailFaceId!)} alt="" />
                  </Show>
                </span>
                <span class="min-w-0 flex-1 truncate text-left">{personName(person.name)}</span>
                <span class="text-xs muted">{person.faceCount} faces</span>
              </button>
            )}
          </For>
        </div>
      </div>
    </Dialog>
  );
}

type Plan = { state: FaceState; destination?: { id: string; name: string; lock: boolean } };

/**
 * gallery's review model: every face starts at `initial`, a selection takes an action, apply turns the
 * states into one resolve request.
 */
export function useReview(initial: () => FaceState | undefined) {
  const [plans, setPlans] = createSignal<Record<string, Plan>>({});
  const [selected, setSelected] = createSignal<string[]>([]);
  let anchor: string | undefined;

  const stateOf = (id: string): Plan | undefined => plans()[id] ?? (initial() ? { state: initial()! } : undefined);

  const toggle = (id: string, event: MouseEvent, order: string[]) => {
    if (event.shiftKey && anchor) {
      const [a, b] = [order.indexOf(anchor), order.indexOf(id)].sort((x, y) => x - y);
      const range = order.slice(a, b + 1);
      setSelected((current) => [...new Set([...current, ...range])]);
      return;
    }
    anchor = id;
    setSelected((current) => (current.includes(id) ? current.filter((x) => x !== id) : [...current, id]));
  };

  const assign = (plan: Plan, ids = selected()) => {
    setPlans((current) => {
      const next = { ...current };
      for (const id of ids) next[id] = plan;
      return next;
    });
    setSelected([]);
  };

  const unmark = (ids = selected()) => {
    setPlans((current) => {
      const next = { ...current };
      for (const id of ids) delete next[id];
      return next;
    });
    setSelected([]);
  };

  /** the resolve request, `owners` maps each flagged face to the owner the scan suggests. */
  const request = (personId: string, faces: string[], owners: Record<string, string> = {}): Resolve => {
    const groups = new Map<string, { destinationPersonId: string; faceIds: string[]; lock: boolean }>();
    const lists = { stay: [] as string[], lock: [] as string[], detach: [] as string[], unknown: [] as string[] };
    for (const id of faces) {
      const plan = stateOf(id);
      if (!plan) continue;
      if (plan.state === "owner" || plan.state === "other") {
        const destination = plan.state === "owner" ? owners[id] : plan.destination?.id;
        if (!destination) continue;
        const lock = plan.state === "other" && !!plan.destination?.lock;
        const key = `${destination}|${lock}`;
        const group = groups.get(key) ?? { destinationPersonId: destination, faceIds: [], lock };
        group.faceIds.push(id);
        groups.set(key, group);
      } else {
        lists[plan.state].push(id);
      }
    }
    return { personId, moveToPerson: [...groups.values()], ...lists };
  };

  const tally = createMemo(() => {
    const counts: Partial<Record<FaceState, number>> = {};
    for (const plan of Object.values(plans())) counts[plan.state] = (counts[plan.state] ?? 0) + 1;
    return counts;
  });

  return { plans, stateOf, selected, setSelected, toggle, assign, unmark, request, tally };
}

/** the bar under a review: the actions for a selection, else a tally and apply. */
export function ReviewDock(props: {
  selected: number;
  actions: FaceState[];
  tally: string;
  busy: boolean;
  canApply: boolean;
  onAction: (state: FaceState) => void;
  onUnmark?: () => void;
  onClear: () => void;
  onApply: () => void;
}) {
  const icon = (state: FaceState) =>
    ({
      owner: <IconArrowRight class="size-4" />,
      other: <IconArrowRight class="size-4" />,
      stay: <IconHome class="size-4" />,
      lock: <IconLock class="size-4" />,
      unknown: <IconUserQuestion class="size-4" />,
      detach: <IconUserX class="size-4" />,
    })[state];
  return (
    <div class="sticky bottom-3 z-5 mt-6 flex flex-wrap items-center gap-2 rounded-2xl border border-hairline bg-card/95 p-3 shadow-lg backdrop-blur dark:(border-hairline-dark bg-panel/95)">
      <Show
        when={props.selected > 0}
        fallback={
          <>
            <p class="flex-1 text-sm muted">{props.tally}</p>
            <button class="btn-primary" disabled={!props.canApply || props.busy} onClick={() => props.onApply()}>
              {props.busy ? "Applying..." : "Apply"}
            </button>
          </>
        }
      >
        <p class="mr-2 text-sm font-medium">{props.selected} selected</p>
        <For each={props.actions}>
          {(state) => (
            <button
              class={["btn-secondary gap-1.5 text-sm", state === "detach" ? "text-danger dark:text-danger-dark" : ""]}
              title={STATES[state].hint}
              onClick={() => props.onAction(state)}
            >
              {icon(state)} {STATES[state].label}
            </button>
          )}
        </For>
        <Show when={props.onUnmark}>
          <button class="btn-quiet text-sm" onClick={() => props.onUnmark!()}>
            Unmark
          </button>
        </Show>
        <span class="flex-1" />
        <button class="btn-quiet text-sm" onClick={() => props.onClear()}>
          Clear
        </button>
      </Show>
    </div>
  );
}
