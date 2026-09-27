import { Title } from "@solidjs/meta";
import { revalidate } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconDevices from "~icons/tabler/devices";
import IconPencil from "~icons/tabler/pencil";
import IconRestore from "~icons/tabler/restore";
import IconTrash from "~icons/tabler/trash";
import IconUserPlus from "~icons/tabler/user-plus";

import { ApiError, type Session, type User } from "../api";
import { adminUsers, systemConfig } from "../admin/api";
import { on } from "../realtime";
import Avatar from "../components/Avatar";
import Dialog from "../components/Dialog";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import Toggle from "../components/Toggle";
import { getMe } from "../queries";
import { formatSize } from "../settings/api";

const GIB = 1024 ** 3;
const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");

type Draft = {
  name: string;
  email: string;
  password: string;
  storageLabel: string;
  quota: string;
  isAdmin: boolean;
  shouldChangePassword: boolean;
};

const emptyDraft = (): Draft => ({
  name: "",
  email: "",
  password: "",
  storageLabel: "",
  quota: "",
  isAdmin: false,
  shouldChangePassword: true,
});

const quotaBytes = (value: string) => (value.trim() ? Math.round(Number(value) * GIB) : null);

function Input(props: {
  label: string;
  hint?: string;
  value: string;
  onInput: (value: string) => void;
  type?: string;
  required?: boolean;
}) {
  return (
    <label class="flex flex-col gap-1.5 py-1.5">
      <span class="text-[13px] font-medium">{props.label}</span>
      <input
        class="field"
        type={props.type ?? "text"}
        value={props.value}
        required={props.required}
        onInput={(e) => props.onInput(e.currentTarget.value)}
      />
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </label>
  );
}

export default function AdminUsers() {
  const me = createMemo(() => getMe());
  const [users, setUsers] = createSignal<User[]>();
  const [deleteDelay, setDeleteDelay] = createSignal(7);
  const [editing, setEditing] = createSignal<User | "new">();
  const [draft, setDraft] = createSignal<Draft>(emptyDraft());
  const [removing, setRemoving] = createSignal<User>();
  const [sessionsOf, setSessionsOf] = createSignal<{ user: User; list?: Session[] }>();
  const [busy, setBusy] = createSignal(false);

  const load = () =>
    adminUsers.list().then(
      (list) => setUsers(list),
      (error) => toast(message(error)),
    );

  onSettled(() => {
    void load();
    const off = on("on_user_delete", () => void load());
    systemConfig.get().then(
      (config) => setDeleteDelay(config.user.deleteDelay),
      () => {},
    );
    return off;
  });

  const edit = (user: User | "new") => {
    setDraft(
      user === "new"
        ? emptyDraft()
        : {
            name: user.name,
            email: user.email,
            password: "",
            storageLabel: user.storageLabel ?? "",
            quota: user.quotaSizeInBytes === null ? "" : String(+(user.quotaSizeInBytes / GIB).toFixed(2)),
            isAdmin: user.isAdmin,
            shouldChangePassword: user.shouldChangePassword,
          },
    );
    setEditing(user);
  };

  const patch = (changes: Partial<Draft>) => setDraft({ ...draft(), ...changes });

  const save = async (event: SubmitEvent) => {
    event.preventDefault();
    const target = editing();
    if (!target) return;
    const d = draft();
    setBusy(true);
    try {
      if (target === "new") {
        await adminUsers.create({
          email: d.email,
          name: d.name,
          password: d.password,
          storageLabel: d.storageLabel || null,
          quotaSizeInBytes: quotaBytes(d.quota),
          shouldChangePassword: d.shouldChangePassword,
          isAdmin: d.isAdmin,
        });
        toast(`Created ${d.name}`);
      } else {
        await adminUsers.update(target.id, {
          name: d.name,
          email: d.email,
          storageLabel: d.storageLabel,
          quotaSizeInBytes: quotaBytes(d.quota),
          shouldChangePassword: d.shouldChangePassword,
          ...(target.id === me()?.id ? {} : { isAdmin: d.isAdmin }),
          ...(d.password ? { password: d.password } : {}),
        });
        toast(`Saved ${d.name}`);
        if (target.id === me()?.id) revalidate(getMe.key);
      }
      setEditing(undefined);
      await load();
    } catch (error) {
      toast(message(error));
    } finally {
      setBusy(false);
    }
  };

  const removePin = async (user: User) => {
    try {
      await adminUsers.update(user.id, { pinCode: null });
      toast(`Removed the PIN code of ${user.name}`);
    } catch (error) {
      toast(message(error));
    }
  };

  const remove = async () => {
    const user = removing();
    if (!user) return;
    setBusy(true);
    try {
      await adminUsers.remove(user.id);
      toast(`Deleted ${user.name}`);
      setRemoving(undefined);
      await load();
    } catch (error) {
      toast(message(error));
    } finally {
      setBusy(false);
    }
  };

  const restore = async (user: User) => {
    try {
      await adminUsers.restore(user.id);
      toast(`Restored ${user.name}`);
      await load();
    } catch (error) {
      toast(message(error));
    }
  };

  const showSessions = async (user: User) => {
    setSessionsOf({ user });
    try {
      setSessionsOf({ user, list: await adminUsers.sessions(user.id) });
    } catch (error) {
      toast(message(error));
      setSessionsOf(undefined);
    }
  };

  const removalDate = (user: User) => {
    if (!user.deletedAt) return "";
    const date = new Date(Date.parse(user.deletedAt) + deleteDelay() * 86_400_000);
    return date.toLocaleDateString(undefined, { dateStyle: "medium" });
  };

  return (
    <>
      <Title>Users · Administration · Imora</Title>
      <div class="flex flex-col gap-8">
        <div class="flex flex-wrap items-end justify-between gap-4">
          <div>
            <h1 class="display text-4xl">Users</h1>
            <p class="mt-2 text-[15px] muted">Everyone with an account on this server.</p>
          </div>
          <button class="btn-primary py-2.5" onClick={() => edit("new")}>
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
                  <li class={["list-row flex-wrap sm:flex-nowrap", user.deletedAt && "opacity-70"]}>
                    <Avatar user={user} size={40} />
                    <div class="min-w-0 flex-1">
                      <p class="flex flex-wrap items-center gap-2 font-medium">
                        <span class="truncate">{user.name}</span>
                        <Show when={user.isAdmin}>
                          <span class="chip">Admin</span>
                        </Show>
                        <Show when={user.id === me()?.id}>
                          <span class="chip">You</span>
                        </Show>
                        <Show when={user.deletedAt}>
                          <span class="chip bg-danger/12 text-danger dark:(bg-danger-dark/15 text-danger-dark)">
                            Removed on {removalDate(user)}
                          </span>
                        </Show>
                      </p>
                      <p class="truncate text-[13px] muted">
                        {user.email} · {formatSize(user.quotaUsageInBytes ?? 0)}
                        {user.quotaSizeInBytes !== null ? ` of ${formatSize(user.quotaSizeInBytes)}` : ""}
                      </p>
                    </div>
                    <div class="flex shrink-0 items-center gap-1">
                      <Show
                        when={!user.deletedAt}
                        fallback={
                          <button class="btn-quiet" onClick={() => restore(user)}>
                            <IconRestore class="size-4.5" />
                            Restore
                          </button>
                        }
                      >
                        <button
                          class="btn-quiet size-9 px-0"
                          aria-label={`Devices of ${user.name}`}
                          title="Devices"
                          onClick={() => showSessions(user)}
                        >
                          <IconDevices class="size-4.5" />
                        </button>
                        <button
                          class="btn-quiet size-9 px-0"
                          aria-label={`Edit ${user.name}`}
                          title="Edit"
                          onClick={() => edit(user)}
                        >
                          <IconPencil class="size-4.5" />
                        </button>
                        <Show when={user.id !== me()?.id}>
                          <button
                            class="btn-danger size-9 px-0"
                            aria-label={`Delete ${user.name}`}
                            title="Delete"
                            onClick={() => setRemoving(user)}
                          >
                            <IconTrash class="size-4.5" />
                          </button>
                        </Show>
                      </Show>
                    </div>
                  </li>
                )}
              </For>
            </ul>
          )}
        </Show>
      </div>

      <Dialog
        open={!!editing()}
        title={editing() === "new" ? "New user" : "Edit user"}
        onClose={() => setEditing(undefined)}
        footer={
          <button class="btn-primary py-2.5" type="submit" form="user-form" disabled={busy()}>
            {editing() === "new" ? "Create" : "Save"}
          </button>
        }
      >
        <form id="user-form" class="flex flex-col" onSubmit={save}>
          <Input label="Name" value={draft().name} onInput={(name) => patch({ name })} required />
          <Input label="Email" type="email" value={draft().email} onInput={(email) => patch({ email })} required />
          <Input
            label={editing() === "new" ? "Password" : "New password"}
            type="password"
            hint={
              editing() === "new"
                ? "Can stay empty when people sign in with single sign-on."
                : "Leave empty to keep the current password."
            }
            value={draft().password}
            onInput={(password) => patch({ password })}
          />
          <Input
            label="Storage label"
            hint="The folder their files are stored under."
            value={draft().storageLabel}
            onInput={(storageLabel) => patch({ storageLabel })}
          />
          <Input
            label="Quota in GB"
            type="number"
            hint="Leave empty for no limit."
            value={draft().quota}
            onInput={(quota) => patch({ quota })}
          />
          <Toggle
            label="Must change password"
            hint="Asked for a new password at their next sign in."
            checked={draft().shouldChangePassword}
            onChange={(shouldChangePassword) => patch({ shouldChangePassword })}
          />
          <Show when={editing() === "new" || (editing() as User).id !== me()?.id}>
            <Toggle
              label="Administrator"
              hint="Can manage users and server settings."
              checked={draft().isAdmin}
              onChange={(isAdmin) => patch({ isAdmin })}
            />
          </Show>
          <Show when={editing() !== "new"}>
            <button type="button" class="btn-danger mt-2 self-start" onClick={() => removePin(editing() as User)}>
              Remove their PIN code
            </button>
          </Show>
        </form>
      </Dialog>

      <Dialog
        open={!!removing()}
        title={`Delete ${removing()?.name ?? ""}?`}
        onClose={() => setRemoving(undefined)}
        footer={
          <>
            <button class="btn-quiet" onClick={() => setRemoving(undefined)}>
              Cancel
            </button>
            <button
              class="btn-danger bg-danger px-5 py-2.5 text-white hover:bg-danger/90 dark:(bg-danger-dark text-ink)"
              onClick={remove}
              disabled={busy()}
            >
              Delete
            </button>
          </>
        }
      >
        <p class="text-[15px]">
          Their account and albums are hidden right away. Their photos and data are removed for good after{" "}
          {deleteDelay()} {deleteDelay() === 1 ? "day" : "days"}, until then you can restore them.
        </p>
      </Dialog>

      <Dialog
        open={!!sessionsOf()}
        title={`Devices of ${sessionsOf()?.user.name ?? ""}`}
        onClose={() => setSessionsOf(undefined)}
      >
        <Show when={sessionsOf()?.list} fallback={<Spinner />}>
          {(list) => (
            <Show when={list().length} fallback={<p class="text-[14px] muted">Not signed in anywhere.</p>}>
              <ul class="flex flex-col divide-y divide-hairline dark:divide-hairline-dark">
                <For each={list()}>
                  {(session) => (
                    <li class="py-3">
                      <p class="font-medium">
                        {[session.deviceType || "Unknown device", session.deviceOS].filter(Boolean).join(" on ")}
                      </p>
                      <p class="text-[13px] muted">
                        Last active{" "}
                        {new Date(session.updatedAt).toLocaleString(undefined, {
                          dateStyle: "medium",
                          timeStyle: "short",
                        })}
                      </p>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          )}
        </Show>
      </Dialog>
    </>
  );
}
