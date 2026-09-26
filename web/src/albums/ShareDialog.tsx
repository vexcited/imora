import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import IconCheck from "~icons/tabler/check";

import Alert from "../components/Alert";
import Avatar from "../components/Avatar";
import Dialog from "../components/Dialog";
import { sharedLinks, type SharedLink } from "../sharing/api";
import LinkList from "../sharing/LinkList";
import { albums, listUsers, type Album, type AlbumRole, type UserSummary } from "./api";

const roleLabels: Record<AlbumRole, string> = { owner: "Owner", editor: "Can edit", viewer: "Can view" };

/** members of an album with their roles, and people to invite. */
export default function ShareDialog(props: {
  album: Album;
  userId: string;
  open: boolean;
  onClose: () => void;
  onChange: () => void;
}) {
  const [users, setUsers] = createSignal<UserSummary[]>([]);
  const [picked, setPicked] = createSignal(new Set<string>());
  const [role, setRole] = createSignal<AlbumRole>("editor");
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const [links, setLinks] = createSignal<SharedLink[]>([]);

  const myRole = createMemo(() => props.album.albumUsers.find((u) => u.user.id === props.userId)?.role);
  const canShare = () => myRole() === "owner" || myRole() === "editor";
  const candidates = createMemo(() =>
    users().filter((user) => !props.album.albumUsers.some((member) => member.user.id === user.id)),
  );

  createEffect(
    () => [props.open, canShare(), props.album.id] as const,
    ([open, share, albumId]) => {
      if (!open) return;
      setPicked(new Set<string>());
      setError(undefined);
      listUsers()
        .then(setUsers)
        .catch(() => setUsers([]));
      loadLinks(share, albumId);
    },
  );

  // links are managed by owners and editors, gallery's `album.share`.
  const loadLinks = (share = canShare(), albumId = props.album.id) => {
    if (!share) return setLinks([]);
    sharedLinks
      .list(albumId)
      .then(setLinks)
      .catch(() => setLinks([]));
  };

  const run = async (task: () => Promise<unknown>) => {
    setBusy(true);
    setError(undefined);
    try {
      await task();
      props.onChange();
    } catch (error) {
      setError((error as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const invite = () =>
    run(async () => {
      await albums.addUsers(
        props.album.id,
        [...picked()].map((userId) => ({ userId, role: role() })),
      );
      setPicked(new Set<string>());
    });

  const toggle = (id: string) =>
    setPicked((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  return (
    <Dialog
      open={props.open}
      title="Share album"
      onClose={props.onClose}
      footer={
        canShare() && picked().size > 0 ? (
          <>
            <select
              class="rounded-full bg-well px-3 py-2 text-[13px] font-medium outline-none dark:bg-panel-raised"
              value={role()}
              onChange={(event) => setRole(event.currentTarget.value as AlbumRole)}
            >
              <option value="editor">Can edit</option>
              <option value="viewer">Can view</option>
            </select>
            <button class="btn-primary py-2" disabled={busy()} onClick={invite}>
              Invite {picked().size}
            </button>
          </>
        ) : undefined
      }
    >
      <div class="flex flex-col gap-5">
        <Show when={error()}>{(message) => <Alert message={message()} />}</Show>

        <section>
          <h3 class="section-label px-0">People with access</h3>
          <For each={props.album.albumUsers} keyed={(member) => member.user.id}>
            {(member) => (
              <div class="flex items-center gap-3 py-2">
                <Avatar user={member().user} size={36} />
                <span class="min-w-0 flex-1">
                  <span class="block truncate text-[15px] font-medium">
                    {member().user.name}
                    {member().user.id === props.userId ? " (you)" : ""}
                  </span>
                  <span class="block truncate text-[13px] muted">{member().user.email}</span>
                </span>
                <Show
                  when={myRole() === "owner" && member().role !== "owner"}
                  fallback={<span class="text-[13px] muted">{roleLabels[member().role]}</span>}
                >
                  <select
                    class="rounded-full bg-well px-2.5 py-1 text-[13px] outline-none dark:bg-panel-raised"
                    value={member().role}
                    disabled={busy()}
                    onChange={(event) => {
                      const value = event.currentTarget.value;
                      run(() =>
                        value === "remove"
                          ? albums.removeUser(props.album.id, member().user.id)
                          : albums.updateUser(props.album.id, member().user.id, value as AlbumRole),
                      );
                    }}
                  >
                    <option value="editor">Can edit</option>
                    <option value="viewer">Can view</option>
                    <option value="remove">Remove</option>
                  </select>
                </Show>
              </div>
            )}
          </For>
        </section>

        <Show when={canShare()}>
          <LinkList
            albumId={props.album.id}
            links={links()}
            onChange={() => {
              loadLinks();
              props.onChange();
            }}
          />
        </Show>

        <Show when={canShare() && candidates().length > 0}>
          <section>
            <h3 class="section-label px-0">Invite people</h3>
            <For each={candidates()} keyed={(user) => user.id}>
              {(user) => (
                <button
                  class="flex w-full items-center gap-3 rounded-2xl px-1 py-2 text-left transition hover:bg-well dark:hover:bg-panel-raised"
                  aria-pressed={picked().has(user().id) ? "true" : "false"}
                  onClick={() => toggle(user().id)}
                >
                  <Avatar user={user()} size={36} />
                  <span class="min-w-0 flex-1">
                    <span class="block truncate text-[15px] font-medium">{user().name}</span>
                    <span class="block truncate text-[13px] muted">{user().email}</span>
                  </span>
                  <span
                    class={[
                      "grid size-6 place-items-center rounded-full border transition",
                      picked().has(user().id)
                        ? "border-grape bg-grape text-white dark:(border-wisteria bg-wisteria text-ink)"
                        : "border-hairline dark:border-hairline-dark",
                    ]}
                  >
                    <Show when={picked().has(user().id)}>
                      <IconCheck class="size-4" />
                    </Show>
                  </span>
                </button>
              )}
            </For>
          </section>
        </Show>
      </div>
    </Dialog>
  );
}
