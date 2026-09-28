import { Title } from "@solidjs/meta";
import { useNavigate, useParams, useSearchParams } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconExternal from "~icons/tabler/external-link";
import IconLink from "~icons/tabler/link";
import IconPencil from "~icons/tabler/pencil";
import IconPhotos from "~icons/tabler/photo";
import IconTrash from "~icons/tabler/trash";

import Alert from "../components/Alert";
import Spinner from "../components/Spinner";
import { getServerConfig } from "../queries";
import { linkUrl, sharedLinks, type LinkOptions, type SharedLink } from "../sharing/api";
import LinkDialog, { CopyLink } from "../sharing/LinkDialog";
import { LinkBadges } from "../sharing/LinkList";

function cover(link: SharedLink) {
  const id = link.album?.albumThumbnailAssetId ?? link.assets[0]?.id;
  return id ? `/api/assets/${id}/thumbnail?size=thumbnail&edited=true` : undefined;
}

function LinkCard(props: { link: SharedLink; onEdit: () => void; onDelete: () => void }) {
  const config = createMemo(() => getServerConfig());
  const title = () =>
    props.link.album ? props.link.album.albumName || "Untitled album" : props.link.description || "Selected photos";

  return (
    <div class="surface flex flex-col gap-3 p-4 sm:flex-row sm:items-center">
      <div class="flex min-w-0 flex-1 items-center gap-3.5">
        <span class="grid size-16 shrink-0 place-items-center overflow-hidden rounded-2xl bg-well text-graphite dark:bg-panel-raised">
          <Show when={cover(props.link)} fallback={<IconPhotos class="size-6" />}>
            {(src) => <img class="size-full object-cover" src={src()} alt="" loading="lazy" />}
          </Show>
        </span>
        <span class="min-w-0 flex-1">
          <span class="block truncate text-[15px] font-semibold">{title()}</span>
          <Show when={props.link.album && props.link.description}>
            <span class="block truncate text-[13px] muted">{props.link.description}</span>
          </Show>
          <LinkBadges link={props.link} />
        </span>
      </div>
      <div class="flex items-center gap-1 sm:w-[26rem]">
        <div class="min-w-0 flex-1">
          <CopyLink link={props.link} />
        </div>
        <a class="btn-quiet size-9 px-0" href={linkUrl(props.link, config())} target="_blank" aria-label="Open link">
          <IconExternal class="size-4.5" />
        </a>
        <button class="btn-quiet size-9 px-0" aria-label="Edit link" onClick={() => props.onEdit()}>
          <IconPencil class="size-4.5" />
        </button>
        <button class="btn-danger size-9 px-0" aria-label="Delete link" onClick={() => props.onDelete()}>
          <IconTrash class="size-4.5" />
        </button>
      </div>
    </div>
  );
}

const TABS = [
  ["all", "All"],
  ["album", "Albums"],
  ["individual", "Individual shares"],
] as const;
type Tab = (typeof TABS)[number][0];

export default function SharedLinks() {
  const navigate = useNavigate();
  // gallery's `/shared-links/<id>/edit` opens the edit dialog over the list, `?filter=` picks a tab.
  const params = useParams<{ id?: string }>();
  const [search, setSearch] = useSearchParams<{ filter?: string }>();
  const [links, setLinks] = createSignal<SharedLink[]>();
  const [error, setError] = createSignal<string>();
  const tab = (): Tab => (search.filter === "album" || search.filter === "individual" ? search.filter : "all");
  const shown = createMemo(() =>
    (links() ?? []).filter(
      (link) =>
        tab() === "all" ||
        (link.type === "ALBUM" && tab() === "album") ||
        (link.type === "INDIVIDUAL" && tab() === "individual"),
    ),
  );
  const editing = createMemo(() => (params.id ? links()?.find((link) => link.id === params.id) : undefined));
  const listUrl = () => `/shared-links${search.filter ? `?${new URLSearchParams({ filter: search.filter })}` : ""}`;
  const setEditing = (link: SharedLink | undefined) =>
    navigate(link ? `/shared-links/${link.id}/edit${window.location.search}` : listUrl());

  const load = () =>
    sharedLinks
      .list()
      .then(setLinks)
      .catch((error) => setError(error.message));
  onSettled(() => void load());

  const save = async (options: LinkOptions) => {
    const link = await sharedLinks.update(editing()!.id, options);
    await load();
    return link;
  };

  const remove = async (link: SharedLink) => {
    if (!confirm("Delete this link? Anyone using it loses access.")) return;
    try {
      await sharedLinks.remove(link.id);
      await load();
    } catch (error) {
      setError((error as Error).message);
    }
  };

  return (
    <>
      <Title>Shared links · Imora</Title>
      <div class="mx-auto flex max-w-4xl flex-col gap-6 px-4 pb-16 pt-10 sm:px-6">
        <div>
          <h1 class="display text-4xl sm:text-5xl">Shared links</h1>
          <p class="pt-2 text-[15px] muted">Albums and photos anyone with the link can open.</p>
        </div>
        <div class="flex w-fit rounded-full bg-well p-1 dark:bg-panel-raised" role="tablist">
          <For each={TABS}>
            {([value, label]) => (
              <button
                role="tab"
                aria-selected={tab() === value ? "true" : "false"}
                class={[
                  "rounded-full px-4 py-1.5 text-[13px] font-medium transition",
                  tab() === value ? "bg-card shadow-sm dark:bg-panel" : "muted hover:text-ink dark:hover:text-snow",
                ]}
                onClick={() => setSearch({ filter: value })}
              >
                {label}
              </button>
            )}
          </For>
        </div>
        <Show when={error()}>{(message) => <Alert message={message()} />}</Show>
        <Show
          when={links()}
          fallback={
            <Show when={!error()}>
              <div class="grid h-48 place-items-center">
                <Spinner />
              </div>
            </Show>
          }
        >
          <Show
            when={shown().length > 0}
            fallback={
              <div class="flex flex-col items-center gap-3 py-20 text-center muted">
                <IconLink class="size-12" />
                <p class="text-[15px]">Nothing is shared yet. Share an album or select photos to make a link.</p>
              </div>
            }
          >
            <div class="flex flex-col gap-3">
              <For each={shown()} keyed={(link) => link.id}>
                {(link) => <LinkCard link={link()} onEdit={() => setEditing(link())} onDelete={() => remove(link())} />}
              </For>
            </div>
          </Show>
        </Show>
      </div>
      <LinkDialog
        open={!!editing()}
        title="Edit link"
        link={editing()}
        onClose={() => setEditing(undefined)}
        onSave={save}
      />
    </>
  );
}
