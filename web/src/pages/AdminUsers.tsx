import { Title } from "@solidjs/meta";
import { useNavigate } from "@solidjs/router";
import { createSignal, For, onSettled, Show } from "solid-js";
import IconInfinity from "~icons/tabler/infinity";
import IconLockCog from "~icons/tabler/lock-cog";
import IconPasswordUser from "~icons/tabler/password-user";
import IconPencil from "~icons/tabler/pencil";
import IconRestore from "~icons/tabler/restore";
import IconTrash from "~icons/tabler/trash";
import IconUserPlus from "~icons/tabler/user-plus";

import type { User } from "../api";
import { adminUsers, systemConfig } from "../admin/api";
import { createUserActions, errorMessage } from "../admin/UserDialogs";
import { on } from "../realtime";
import Avatar from "../components/Avatar";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { formatSize } from "../settings/api";

export default function AdminUsers() {
  const [users, setUsers] = createSignal<User[]>();

  const load = () =>
    adminUsers.list().then(
      (list) => setUsers(list),
      (error) => toast(errorMessage(error)),
    );
  const navigate = useNavigate();
  // gallery's `/admin/users/new` is the create dialog over the list.
  const creating = window.location.pathname === "/admin/users/new";
  const actions = createUserActions(
    async () => {
      await load();
    },
    () => {
      if (window.location.pathname === "/admin/users/new") navigate("/admin/users", { replace: true });
    },
  );

  onSettled(() => {
    if (creating) actions.edit("new");
    void load();
    const off = on("on_user_delete", () => void load());
    systemConfig.get().then(
      (config) => actions.setDeleteDelay(config.user.deleteDelay),
      () => {},
    );
    return off;
  });

  const IconButton = (props: { label: string; danger?: boolean; onClick: () => void; children: unknown }) => (
    <button
      class={[props.danger ? "btn-danger" : "btn-quiet", "size-9 px-0"]}
      aria-label={props.label}
      title={props.label}
      onClick={(event) => {
        event.preventDefault();
        props.onClick();
      }}
    >
      {props.children as never}
    </button>
  );

  return (
    <>
      <Title>Users · Administration · Imora</Title>
      <div class="flex flex-col gap-8">
        <div class="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 class="display text-4xl">Users</h1>
            <p class="mt-2 text-[15px] muted">Everyone with an account on this server.</p>
          </div>
          <button class="btn-primary py-2.5" onClick={() => actions.edit("new")}>
            <IconUserPlus class="size-5" />
            New user
          </button>
        </div>

        <Show
          when={users()}
          fallback={
            <div class="grid h-40 place-items-center">
              <Spinner />
            </div>
          }
        >
          {(list) => (
            <ul class="list-card">
              <For each={list()}>
                {(user) => (
                  <li>
                    <a
                      href={`/admin/users/${user.id}`}
                      class={[
                        "list-row flex-wrap transition hover:bg-black/3 sm:flex-nowrap dark:hover:bg-white/4",
                        user.deletedAt && "opacity-70",
                      ]}
                    >
                      <Avatar user={user} size={40} />
                      <div class="min-w-0 flex-1">
                        <p class="flex flex-wrap items-center gap-2 font-medium">
                          <span class="truncate">{user.name}</span>
                          <Show when={user.isAdmin}>
                            <span class="chip">Admin</span>
                          </Show>
                          <Show when={actions.isSelf(user)}>
                            <span class="chip">You</span>
                          </Show>
                          <Show when={user.deletedAt}>
                            <span class="chip bg-danger/12 text-danger dark:(bg-danger-dark/15 text-danger-dark)">
                              Removed on {actions.removalDate(user)}
                            </span>
                          </Show>
                        </p>
                        <p class="flex items-center gap-1 truncate text-[13px] muted">
                          {user.email} · {formatSize(user.quotaUsageInBytes ?? 0)} of
                          <Show when={user.quotaSizeInBytes !== null} fallback={<IconInfinity class="size-4" />}>
                            {formatSize(user.quotaSizeInBytes ?? 0)}
                          </Show>
                        </p>
                      </div>
                      <div class="flex shrink-0 items-center gap-1">
                        <Show
                          when={!user.deletedAt}
                          fallback={
                            <button
                              class="btn-quiet"
                              onClick={(event) => {
                                event.preventDefault();
                                actions.restore(user);
                              }}
                            >
                              <IconRestore class="size-4.5" />
                              Restore
                            </button>
                          }
                        >
                          <IconButton label={`Edit ${user.name}`} onClick={() => actions.edit(user)}>
                            <IconPencil class="size-4.5" />
                          </IconButton>
                          <Show when={!actions.isSelf(user)}>
                            <IconButton
                              label={`Reset the password of ${user.name}`}
                              onClick={() => actions.resetPassword(user)}
                            >
                              <IconPasswordUser class="size-4.5" />
                            </IconButton>
                          </Show>
                          <IconButton
                            label={`Reset the PIN code of ${user.name}`}
                            onClick={() => actions.resetPin(user)}
                          >
                            <IconLockCog class="size-4.5" />
                          </IconButton>
                          <Show when={!actions.isSelf(user)}>
                            <IconButton label={`Delete ${user.name}`} danger onClick={() => actions.remove(user)}>
                              <IconTrash class="size-4.5" />
                            </IconButton>
                          </Show>
                        </Show>
                      </div>
                    </a>
                  </li>
                )}
              </For>
            </ul>
          )}
        </Show>
      </div>
      <actions.Dialogs />
    </>
  );
}
