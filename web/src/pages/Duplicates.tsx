// gallery's duplicates utility: one group at a time, each photo marked keep or trash, the details
// that differ side by side. resolving trashes what is not kept and merges its details into the keeper.

import { Title } from "@solidjs/meta";
import { useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconCheck from "~icons/tabler/check";
import IconChevronDown from "~icons/tabler/chevron-down";
import IconChevronLeft from "~icons/tabler/chevron-left";
import IconChevronRight from "~icons/tabler/chevron-right";
import IconChevronUp from "~icons/tabler/chevron-up";
import IconFirst from "~icons/tabler/chevrons-left";
import IconLast from "~icons/tabler/chevrons-right";
import IconHeart from "~icons/tabler/heart-filled";
import IconStack from "~icons/tabler/stack-2";
import IconTrash from "~icons/tabler/trash";
import IconZoom from "~icons/tabler/zoom-in";

import { albums, type Album } from "../albums/api";
import ConfirmDialog from "../components/ConfirmDialog";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { type DuplicateGroup, duplicates as api } from "../duplicates/api";
import { differing, FIELDS } from "../duplicates/fields";
import { getFeatures, getMe } from "../queries";
import { assetCount } from "../trash";
import { type Asset, mediaUrl, stacks } from "../viewer/api";
import Viewer from "../viewer/Viewer";

const VISIBLE = 5;
const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

function Card(props: {
  asset: Asset;
  keep: boolean;
  differing: Set<string>;
  more: boolean;
  onToggle: () => void;
  onView: () => void;
}) {
  const [inAlbums, setInAlbums] = createSignal<Album[]>();
  onSettled(() => {
    albums
      .list({ assetId: props.asset.id })
      .then(setInAlbums)
      .catch(() => setInAlbums([]));
  });
  const rows = createMemo(() =>
    FIELDS.filter((field) => field.keys.some((key) => props.differing.has(key))).slice(
      0,
      props.more ? undefined : VISIBLE,
    ),
  );
  return (
    <div class="min-w-60 flex-1 overflow-hidden rounded-xl border border-hairline dark:border-hairline-dark">
      <div class="relative">
        <button
          class="relative block w-full cursor-pointer"
          aria-pressed={props.keep ? "true" : "false"}
          aria-label="Keep"
          onClick={props.onToggle}
        >
          <img
            src={mediaUrl(props.asset.id, "thumbnail", undefined, props.asset.thumbhash)}
            alt=""
            draggable={false}
            class="h-60 w-full object-cover"
          />
          <Show when={props.asset.isFavorite}>
            <IconHeart class="absolute bottom-2 left-2 size-6 text-white drop-shadow" />
          </Show>
          <span
            class={[
              "absolute bottom-1.5 right-3 rounded-xl px-4 py-1 text-xs text-black",
              props.keep ? "bg-green-400/90" : "bg-red-300/90",
            ]}
          >
            {props.keep ? "Keep" : "Trash"}
          </span>
          <Show when={props.asset.stack?.assetCount}>
            <span class="absolute right-3 top-2 flex items-center gap-1 rounded-xl bg-grape/90 px-2 py-1 text-xs text-white">
              {props.asset.stack!.assetCount}
              <IconStack class="size-4" />
            </span>
          </Show>
        </button>
        <button
          class="absolute left-1 top-1 grid size-9 place-items-center rounded-full bg-black/35 text-white/85 transition hover:bg-black/55 hover:text-white"
          title="View"
          aria-label="View"
          onClick={props.onView}
        >
          <IconZoom class="size-4.5" />
        </button>
      </div>
      <div class={["grid gap-y-2 px-3 py-2.5 text-[13px] transition-colors", props.keep ? "bg-green-500/10" : ""]}>
        <For each={rows()}>
          {(field) => (
            <div
              class="min-w-0 border-b border-hairline pb-1.5 dark:border-hairline-dark"
              title={field.tooltip?.(props.asset) ?? field.title}
            >
              <p class="text-[11px] uppercase tracking-wide muted">{field.title}</p>
              <p class="truncate">{field.render(props.asset)}</p>
            </div>
          )}
        </For>
        <div class="min-w-0">
          <p class="text-[11px] uppercase tracking-wide muted">Albums</p>
          <p class="truncate">
            <Show when={inAlbums()} fallback="Scanning for album...">
              {inAlbums()!.length === 1
                ? inAlbums()![0].albumName
                : `In ${plural(inAlbums()!.length, "album", "albums")}`}
            </Show>
          </p>
        </div>
      </div>
    </div>
  );
}

export default function Duplicates() {
  const navigate = useNavigate();
  const params = useParams<{ assetId?: string }>();
  const [search, setSearch] = useSearchParams<{ index?: string }>();
  const user = createMemo(() => getMe());
  const features = createMemo(() => getFeatures());
  const [groups, setGroups] = createSignal<DuplicateGroup[]>();
  const [keep, setKeep] = createSignal(new Set<string>());
  const [more, setMore] = createSignal(false);
  const [confirm, setConfirm] = createSignal<{
    title: string;
    text: string;
    action: string;
    run: () => Promise<void>;
  }>();

  onSettled(() => {
    api.list().then(setGroups, (error: Error) => {
      setGroups([]);
      toast(error.message);
    });
  });

  const index = createMemo(() => {
    const list = groups() ?? [];
    const parsed = Math.trunc(Number(search.index ?? "0"));
    return Math.max(0, Math.min(Number.isNaN(parsed) ? 0 : parsed, list.length - 1));
  });
  const group = createMemo(() => groups()?.[index()]);
  const differs = createMemo(() => differing(group()?.assets ?? []));
  const differCount = createMemo(() => FIELDS.filter((field) => field.keys.some((key) => differs().has(key))).length);
  const trashCount = () => (group()?.assets.length ?? 0) - keep().size;

  // a new group starts from the server's suggestion, or its first photo.
  createEffect(group, (current) => {
    if (!current) return;
    setKeep(
      new Set(
        current.suggestedKeepAssetIds.length ? current.suggestedKeepAssetIds : [current.assets[0]?.id].filter(Boolean),
      ),
    );
  });

  const goTo = (next: number) => {
    const list = groups() ?? [];
    setSearch({ index: String(Math.max(0, Math.min(next, list.length - 1))) });
  };

  const trashing = () => features()?.trash !== false;
  const deletedToast = (count: number) => {
    if (count) toast(trashing() ? `Moved ${assetCount(count)} to trash` : `Permanently deleted ${assetCount(count)}`);
  };
  const drop = (id: string) => setGroups((list) => list?.filter((g) => g.duplicateId !== id));

  const resolve = async () => {
    const current = group();
    if (!current) return;
    const trashIds = current.assets.map((a) => a.id).filter((id) => !keep().has(id));
    const run = async () => {
      const [result] = await api.resolve([
        { duplicateId: current.duplicateId, keepAssetIds: [...keep()], trashAssetIds: trashIds },
      ]);
      if (!result?.success) throw new Error(result?.errorMessage || result?.error || "Unable to resolve duplicate");
      drop(current.duplicateId);
      deletedToast(trashIds.length);
      goTo(index());
    };
    if (trashIds.length && !trashing()) {
      setConfirm({
        title: "Permanently delete",
        text: "Are you sure you want to permanently delete these duplicates?",
        action: "Permanently delete",
        run,
      });
    } else await run().catch((error: Error) => toast(`Unable to resolve duplicate: ${error.message}`));
  };

  const stack = async () => {
    const current = group();
    if (!current || keep().size !== 1) return;
    // the kept photo goes first, the server makes the first id the primary.
    const ids = current.assets.map((a) => a.id).sort((a, b) => Number(keep().has(b)) - Number(keep().has(a)));
    try {
      await stacks.create(ids);
      await api.clear(ids);
      drop(current.duplicateId);
      goTo(index());
    } catch (error) {
      toast(`Unable to resolve duplicate: ${(error as Error).message}`);
    }
  };

  const deduplicateAll = () => {
    const list = groups() ?? [];
    const plan = list.map((g) => {
      const kept = new Set(g.suggestedKeepAssetIds);
      return {
        duplicateId: g.duplicateId,
        keepAssetIds: g.suggestedKeepAssetIds,
        trashAssetIds: g.assets.map((a) => a.id).filter((id) => !kept.has(id)),
      };
    });
    const count = plan.reduce((sum, g) => sum + g.trashAssetIds.length, 0);
    const assets = plural(count, "duplicate asset", "duplicate assets");
    setConfirm({
      title: "Deduplicate All",
      text: trashing()
        ? `Are you sure you want to bulk trash ${assets}? This will keep the largest asset of each group and trash all other duplicates.`
        : `Are you sure you want to bulk delete ${assets}? This will keep the largest asset of each group and permanently delete all other duplicates. You cannot undo this action!`,
      action: trashing() ? "Confirm" : "Permanently delete",
      run: async () => {
        const results = await api.resolve(plan);
        if (results.some((r) => !r.success)) toast("Unable to resolve duplicate");
        setGroups([]);
        deletedToast(count);
        setSearch({ index: undefined });
      },
    });
  };

  const keepAll = () => {
    const ids = (groups() ?? []).map((g) => g.duplicateId);
    setConfirm({
      title: "Keep All",
      text: `Are you sure you want to keep ${plural(ids.length, "duplicate asset", "duplicate assets")}? This will resolve all duplicate groups without deleting anything.`,
      action: "Confirm",
      run: async () => {
        await api.dismiss(ids);
        setGroups([]);
        toast("Resolved all duplicates");
        setSearch({ index: undefined });
      },
    });
  };

  const viewerBase = () => `/utilities/duplicates`;
  const open = (asset: Asset) => navigate(`${viewerBase()}/photos/${asset.id}${location.search}`);
  const neighbor = async (id: string, step: 1 | -1) => {
    const list = group()?.assets ?? [];
    const at = list.findIndex((a) => a.id === id);
    return at < 0 ? undefined : list[at + step];
  };

  // gallery's shortcuts: a keeps all, d trashes all, s views, shift+c resolves, shift+s stacks, arrows walk groups.
  onSettled(() => {
    const onKey = (event: KeyboardEvent) => {
      if (params.assetId || event.metaKey || event.ctrlKey || event.altKey) return;
      if ((event.target as HTMLElement).closest("input, textarea, dialog[open]")) return;
      const current = group();
      if (!current) return;
      const key = event.key.toLowerCase();
      if (event.key === "ArrowLeft") goTo(index() - 1);
      else if (event.key === "ArrowRight") goTo(index() + 1);
      else if (key === "a" && !event.shiftKey) setKeep(new Set(current.assets.map((a) => a.id)));
      else if (key === "d" && !event.shiftKey) setKeep(new Set<string>());
      else if (key === "s" && !event.shiftKey) open(current.assets[0]);
      else if (key === "c" && event.shiftKey) void resolve();
      else if (key === "s" && event.shiftKey) void stack();
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <>
      <Title>Duplicates · Imora</Title>
      <div class="px-4 py-6 sm:px-8">
        <div class="mb-4 flex flex-wrap items-center gap-3">
          <h1 class="display text-2xl">Duplicates ({(groups()?.length ?? 0).toLocaleString()})</h1>
          <div class="ml-auto flex gap-1">
            <button class="btn-quiet" disabled={!groups()?.length} onClick={deduplicateAll}>
              <IconTrash class="size-4.5" />
              <span class="hidden md:inline">Deduplicate All</span>
            </button>
            <button class="btn-quiet" disabled={!groups()?.length} onClick={keepAll}>
              <IconCheck class="size-4.5" />
              <span class="hidden md:inline">Keep All</span>
            </button>
          </div>
        </div>

        <Show when={groups()} fallback={<Spinner />}>
          <Show when={group()} fallback={<p class="py-16 text-center text-lg">No duplicates were found.</p>}>
            {(current) => (
              <>
                <p class="mb-4 text-[13px] muted">Resolve each group by indicating which, if any, are duplicates.</p>
                <div class="mx-auto mb-4 max-w-5xl rounded-3xl border border-hairline py-6 dark:border-hairline-dark">
                  <div class="mb-4 flex flex-wrap justify-between gap-3 px-6">
                    <div class="flex">
                      <button
                        class="btn-primary rounded-r-none"
                        onClick={() => setKeep(new Set(current().assets.map((a) => a.id)))}
                      >
                        <IconCheck class="size-4" />
                        Select keep all
                      </button>
                      <button class="btn-secondary rounded-l-none" onClick={() => setKeep(new Set<string>())}>
                        <IconTrash class="size-4" />
                        Select trash all
                      </button>
                    </div>
                    <div class="flex">
                      <Show
                        when={trashCount() > 0}
                        fallback={
                          <button
                            class="btn-primary rounded-r-none bg-green-600 hover:bg-green-700"
                            onClick={() => void resolve()}
                          >
                            <IconCheck class="size-4" />
                            Keep All
                          </button>
                        }
                      >
                        <button class="btn-danger rounded-r-none" onClick={() => void resolve()}>
                          <IconTrash class="size-4" />
                          {trashCount() === current().assets.length ? "Trash All" : `Trash ${trashCount()}`}
                        </button>
                      </Show>
                      <button
                        class="btn-secondary rounded-l-none"
                        disabled={keep().size !== 1}
                        onClick={() => void stack()}
                      >
                        <IconStack class="size-4" />
                        Stack
                      </button>
                    </div>
                  </div>
                  <div class="overflow-x-auto p-2">
                    <div class="mx-auto flex w-fit min-w-full gap-1.5">
                      <For each={current().assets} keyed={(asset) => asset.id}>
                        {(asset) => (
                          <Card
                            asset={asset()}
                            keep={keep().has(asset().id)}
                            differing={differs()}
                            more={more()}
                            onToggle={() =>
                              setKeep((set) => {
                                const next = new Set(set);
                                if (next.has(asset().id)) next.delete(asset().id);
                                else next.add(asset().id);
                                return next;
                              })
                            }
                            onView={() => open(asset())}
                          />
                        )}
                      </For>
                    </div>
                  </div>
                  <Show when={differCount() > VISIBLE}>
                    <div class="flex justify-center pb-2">
                      <button class="btn-quiet" onClick={() => setMore((v) => !v)}>
                        <Show when={more()} fallback={<IconChevronDown class="size-4" />}>
                          <IconChevronUp class="size-4" />
                        </Show>
                        {more()
                          ? "Show less"
                          : `Show ${differCount() - VISIBLE} more ${differCount() - VISIBLE === 1 ? "field" : "fields"}`}
                      </button>
                    </div>
                  </Show>
                </div>
                <div class="mx-auto mb-16 flex max-w-5xl items-center justify-between sm:px-6">
                  <div class="flex">
                    <button class="btn-primary rounded-r-none" disabled={index() === 0} onClick={() => goTo(0)}>
                      <IconFirst class="size-4" />
                      First
                    </button>
                    <button
                      class="btn-primary rounded-l-none"
                      disabled={index() === 0}
                      onClick={() => goTo(index() - 1)}
                    >
                      <IconChevronLeft class="size-4" />
                      Previous
                    </button>
                  </div>
                  <p class="rounded-lg border border-hairline px-3 py-1 text-xs md:px-6 md:text-sm dark:border-hairline-dark">
                    {index() + 1} / {groups()!.length.toLocaleString()}
                  </p>
                  <div class="flex">
                    <button
                      class="btn-primary rounded-r-none"
                      disabled={index() === groups()!.length - 1}
                      onClick={() => goTo(index() + 1)}
                    >
                      Next
                      <IconChevronRight class="size-4" />
                    </button>
                    <button
                      class="btn-primary rounded-l-none"
                      disabled={index() === groups()!.length - 1}
                      onClick={() => goTo(groups()!.length - 1)}
                    >
                      Last
                      <IconLast class="size-4" />
                    </button>
                  </div>
                </div>
              </>
            )}
          </Show>
        </Show>
      </div>

      <ConfirmDialog
        open={!!confirm()}
        title={confirm()?.title ?? ""}
        confirm={confirm()?.action ?? "Confirm"}
        danger
        onConfirm={async () => {
          const pending = confirm();
          setConfirm(undefined);
          await pending?.run().catch((error: Error) => toast(`Unable to resolve duplicate: ${error.message}`));
        }}
        onClose={() => setConfirm(undefined)}
      >
        {confirm()?.text}
      </ConfirmDialog>

      <Show when={params.assetId && user()}>
        <Viewer
          id={params.assetId!}
          me={user()!}
          neighbor={neighbor}
          onNavigate={(id) => navigate(`${viewerBase()}/photos/${id}${location.search}`, { replace: true })}
          onClose={() => navigate(`${viewerBase()}${location.search}`, { replace: true })}
        />
      </Show>
    </>
  );
}
