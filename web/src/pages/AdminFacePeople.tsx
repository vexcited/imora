import { Title } from "@solidjs/meta";
import { createEffect, createSignal, For, onSettled, Show } from "solid-js";
import IconArrowLeft from "~icons/tabler/arrow-left";

import type { User } from "../api";
import { adminUsers } from "../admin/api";
import { getMe } from "../queries";
import { personName } from "../admin/FaceCleanup";
import { faceRepair, faceThumbnail, type OwnerPerson } from "../admin/faceRepair";
import { errorMessage } from "../admin/UserDialogs";
import { toast } from "../components/Toast";

const OWNER_KEY = "imora.faceCleanup.owner";

const readOwner = () => {
  try {
    return localStorage.getItem(OWNER_KEY) ?? undefined;
  } catch {
    return undefined;
  }
};

/** gallery's manual review: any person of any user, to fix faces the scan did not flag. */
export default function AdminFacePeople() {
  const [users, setUsers] = createSignal<User[]>([]);
  const [owner, setOwner] = createSignal<string>();
  const [query, setQuery] = createSignal("");
  const [people, setPeople] = createSignal<OwnerPerson[]>([]);
  const [total, setTotal] = createSignal(0);
  const [page, setPage] = createSignal(0);
  const [more, setMore] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  onSettled(() => {
    Promise.all([adminUsers.list(false), getMe()]).then(
      ([list, me]) => {
        setUsers(list);
        // the owner browsed last, else yourself, like gallery.
        const remembered = readOwner();
        setOwner(list.some((u) => u.id === remembered) ? remembered : (me?.id ?? list[0]?.id));
      },
      (error) => toast(errorMessage(error)),
    );
  });

  const load = async (ownerId: string, text: string, next: number) => {
    const result = await faceRepair.ownerPeople(ownerId, text, next);
    setPeople((current) => (next === 0 ? result.people : [...current, ...result.people]));
    setTotal(result.total);
    setMore(result.hasMore);
    setPage(next);
  };

  createEffect(
    () => [owner(), query()] as const,
    ([ownerId, text]) => {
      if (!ownerId) return;
      try {
        localStorage.setItem(OWNER_KEY, ownerId);
      } catch {}
      clearTimeout(timer);
      timer = setTimeout(() => void load(ownerId, text, 0).catch((error) => toast(errorMessage(error))), 300);
    },
  );

  return (
    <>
      <Title>Face cleanup · Administration · Imora</Title>
      <div class="flex flex-col gap-6">
        <a class="btn-quiet w-fit gap-1.5 px-2" href="/admin/face-cleanup">
          <IconArrowLeft class="size-4" /> Face cleanup
        </a>
        <div>
          <h1 class="display text-4xl">Browse people</h1>
          <p class="mt-2 text-[15px] muted">Open anyone to move, confirm or remove their faces by hand.</p>
        </div>
        <div class="flex flex-wrap gap-3">
          <Show when={users().length > 1}>
            <select class="field max-w-60" value={owner()} onChange={(e) => setOwner(e.currentTarget.value)}>
              <For each={users()}>{(user) => <option value={user.id}>{user.name || user.email}</option>}</For>
            </select>
          </Show>
          <input
            class="field max-w-72"
            placeholder="Search people"
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
          />
          <span class="self-center text-sm muted">
            {people().length} of {total()}
          </span>
        </div>
        <div class="grid grid-cols-[repeat(auto-fill,minmax(130px,1fr))] gap-4">
          <For
            each={people()}
            fallback={<p class="muted">{query() ? "Nobody matches that name." : "No people yet."}</p>}
          >
            {(person) => (
              <a
                class="group flex flex-col items-center gap-2 text-center"
                href={`/admin/face-cleanup/people/${person.id}`}
              >
                <span class="size-24 overflow-hidden rounded-full bg-fill transition group-hover:scale-103 dark:bg-fill-dark">
                  <Show when={person.thumbnailFaceId}>
                    <img
                      class="size-full object-cover"
                      src={faceThumbnail(person.thumbnailFaceId!)}
                      alt=""
                      loading="lazy"
                    />
                  </Show>
                </span>
                <span class={["w-full truncate text-sm font-medium", person.name?.trim() ? "" : "muted"]}>
                  {personName(person.name)}
                </span>
                <span class="text-xs muted">{person.faceCount} faces</span>
              </a>
            )}
          </For>
        </div>
        <Show when={more()}>
          <button class="btn-secondary w-fit" onClick={() => void load(owner()!, query(), page() + 1)}>
            Load more
          </button>
        </Show>
      </div>
    </>
  );
}
