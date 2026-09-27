import { createSignal, For, Show } from "solid-js";
import IconDownload from "~icons/tabler/download";
import IconEye from "~icons/tabler/eye-off";
import IconLink from "~icons/tabler/link";
import IconLock from "~icons/tabler/lock";
import IconPencil from "~icons/tabler/pencil";
import IconTrash from "~icons/tabler/trash";
import IconUpload from "~icons/tabler/upload";

import { sharedLinks, type LinkOptions, type SharedLink } from "./api";
import LinkDialog, { CopyLink } from "./LinkDialog";

/** "expires in 3 days", "expired" or nothing for links without an end. */
export function expiryLabel(link: SharedLink) {
  if (!link.expiresAt) return "";
  const left = new Date(link.expiresAt).getTime() - Date.now();
  if (left <= 0) return "Expired";
  const format = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
  const units: [Intl.RelativeTimeFormatUnit, number][] = [
    ["year", 365 * 86_400_000],
    ["month", 30 * 86_400_000],
    ["day", 86_400_000],
    ["hour", 3_600_000],
    ["minute", 60_000],
  ];
  const [unit, size] = units.find(([, size]) => left >= size) ?? units[units.length - 1];
  return `Expires ${format.format(Math.round(left / size), unit)}`;
}

/** the flags of a link as small badges. */
export function LinkBadges(props: { link: SharedLink }) {
  return (
    <span class="flex flex-wrap items-center gap-1.5 text-[12px] muted">
      <Show when={expiryLabel(props.link)}>
        {(label) => <span class={{ "text-danger dark:text-danger-dark": label() === "Expired" }}>{label()}</span>}
      </Show>
      <Show when={props.link.password}>
        <span class="inline-flex items-center gap-0.5">
          <IconLock class="size-3.5" /> Password
        </span>
      </Show>
      <Show when={props.link.allowDownload}>
        <span class="inline-flex items-center gap-0.5">
          <IconDownload class="size-3.5" /> Downloads
        </span>
      </Show>
      <Show when={props.link.allowUpload}>
        <span class="inline-flex items-center gap-0.5">
          <IconUpload class="size-3.5" /> Uploads
        </span>
      </Show>
      <Show when={!props.link.showMetadata}>
        <span class="inline-flex items-center gap-0.5">
          <IconEye class="size-3.5" /> No metadata
        </span>
      </Show>
    </span>
  );
}

/** the public links of an album, with a button to make a new one. */
export default function LinkList(props: { albumId: string; links: SharedLink[]; onChange: () => void }) {
  const [editing, setEditing] = createSignal<SharedLink | "new">();

  const save = async (options: LinkOptions) => {
    const target = editing();
    const link =
      target && target !== "new"
        ? await sharedLinks.update(target.id, options)
        : await sharedLinks.createForAlbum(props.albumId, options);
    props.onChange();
    return link;
  };

  const remove = async (link: SharedLink) => {
    if (!confirm("Delete this link? Anyone using it loses access.")) return;
    await sharedLinks.remove(link.id);
    props.onChange();
  };

  return (
    <section>
      <div class="flex items-center justify-between pb-1">
        <h3 class="section-label px-0 pb-0">Public links</h3>
        <button class="btn-quiet -mr-2" onClick={() => setEditing("new")}>
          <IconLink class="size-4" />
          New link
        </button>
      </div>
      <Show
        when={props.links.length > 0}
        fallback={<p class="py-2 text-[13px] muted">No one outside the album can see it.</p>}
      >
        <div class="flex flex-col gap-3 pt-1">
          <For each={props.links} keyed={(link) => link.id}>
            {(link) => (
              <div class="flex flex-col gap-2 rounded-2xl border border-hairline p-3 dark:border-hairline-dark">
                <div class="flex items-start gap-2">
                  <span class="min-w-0 flex-1">
                    <span class="block truncate text-[14px] font-medium">
                      {link().description || link().slug || "Link"}
                    </span>
                    <LinkBadges link={link()} />
                  </span>
                  <button class="btn-quiet size-8 px-0" aria-label="Edit link" onClick={() => setEditing(link())}>
                    <IconPencil class="size-4" />
                  </button>
                  <button class="btn-danger size-8 px-0" aria-label="Delete link" onClick={() => remove(link())}>
                    <IconTrash class="size-4" />
                  </button>
                </div>
                <CopyLink link={link()} />
              </div>
            )}
          </For>
        </div>
      </Show>
      <LinkDialog
        open={!!editing()}
        title={editing() === "new" ? "New public link" : "Edit link"}
        link={editing() === "new" ? undefined : (editing() as SharedLink | undefined)}
        onClose={() => setEditing(undefined)}
        onSave={save}
      />
    </section>
  );
}
