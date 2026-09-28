// the dialogs behind every user action of the admin pages: create, edit, delete, restore and the
// password and pin code resets, shared by the user list and a user's own page.

import { revalidate } from "@solidjs/router";
import { createMemo, createSignal, Show } from "solid-js";
import IconCopy from "~icons/tabler/copy";

import { ApiError, type User } from "../api";
import { adminUsers } from "./api";
import Dialog from "../components/Dialog";
import { toast } from "../components/Toast";
import Toggle from "../components/Toggle";
import { getFeatures, getMe } from "../queries";

const GIB = 1024 ** 3;
export const errorMessage = (error: unknown) =>
  error instanceof ApiError ? error.message : "Something went wrong, try again.";

type Draft = {
  name: string;
  email: string;
  password: string;
  storageLabel: string;
  quota: string;
  isAdmin: boolean;
  shouldChangePassword: boolean;
  notify: boolean;
};

const emptyDraft = (): Draft => ({
  name: "",
  email: "",
  password: "",
  storageLabel: "",
  quota: "",
  isAdmin: false,
  shouldChangePassword: true,
  notify: true,
});

const quotaBytes = (value: string) => (value.trim() ? Math.round(Number(value) * GIB) : null);

/** gallery's `generatePassword`: 16 characters, drawn without modulo bias. */
function generatePassword(length = 16) {
  const set = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ,.-{}+!#$%/()=?";
  const maxValid = Math.floor(2 ** 32 / set.length) * set.length;
  let password = "";
  while (password.length < length) {
    const [value] = crypto.getRandomValues(new Uint32Array(1));
    if (value < maxValid) password += set[value % set.length];
  }
  return password;
}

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

type Confirm = { title: string; body: string; action: string; danger?: boolean; run: () => Promise<void> };

/** the user actions and the dialogs they open, `onChanged` runs after anything was saved. */
export function createUserActions(
  onChanged: (user?: User) => void | Promise<void>,
  /** the create or edit dialog closed, gallery's `/admin/users/new` and `/edit` pages go back. */
  onEditClosed?: () => void,
) {
  const me = createMemo(() => getMe());
  const features = createMemo(() => getFeatures());
  const [editing, setEditing] = createSignal<User | "new">();
  const [draft, setDraft] = createSignal<Draft>(emptyDraft());
  const [removing, setRemoving] = createSignal<User>();
  const [confirm, setConfirm] = createSignal<Confirm>();
  const [newPassword, setNewPassword] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);
  const [deleteDelay, setDeleteDelay] = createSignal(7);

  const patch = (changes: Partial<Draft>) => setDraft({ ...draft(), ...changes });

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
            notify: false,
          },
    );
    setEditing(user);
  };

  const run = async (work: () => Promise<User | void>, done: string) => {
    setBusy(true);
    try {
      const user = await work();
      toast(done);
      await onChanged(user ?? undefined);
      return true;
    } catch (error) {
      toast(errorMessage(error));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const save = async (event: SubmitEvent) => {
    event.preventDefault();
    const target = editing();
    if (!target) return;
    const d = draft();
    const ok = await run(
      async () => {
        if (target === "new") {
          return adminUsers.create({
            email: d.email,
            name: d.name,
            password: d.password,
            storageLabel: d.storageLabel || null,
            quotaSizeInBytes: quotaBytes(d.quota),
            shouldChangePassword: d.shouldChangePassword,
            isAdmin: d.isAdmin,
            // gallery only sends the welcome email when email is on.
            notify: features()?.email ? d.notify : undefined,
          });
        }
        const user = await adminUsers.update(target.id, {
          name: d.name,
          email: d.email,
          storageLabel: d.storageLabel,
          quotaSizeInBytes: quotaBytes(d.quota),
          shouldChangePassword: d.shouldChangePassword,
          ...(target.id === me()?.id ? {} : { isAdmin: d.isAdmin }),
          ...(d.password ? { password: d.password } : {}),
        });
        if (target.id === me()?.id) revalidate(getMe.key);
        return user;
      },
      target === "new" ? `Created ${d.name}` : `Saved ${d.name}`,
    );
    if (ok) {
      setEditing(undefined);
      onEditClosed?.();
    }
  };

  const remove = async () => {
    const user = removing();
    if (!user) return;
    if (await run(() => adminUsers.remove(user.id), `Deleted ${user.name}`)) setRemoving(undefined);
  };

  const resetPassword = (user: User) =>
    setConfirm({
      title: "Reset password?",
      body: `${user.name} gets a new temporary password and has to change it at their next sign in.`,
      action: "Reset password",
      run: async () => {
        const password = generatePassword();
        const ok = await run(
          () => adminUsers.update(user.id, { password, shouldChangePassword: true }),
          "Password reset",
        );
        if (ok) setNewPassword(password);
      },
    });

  const resetPin = (user: User) =>
    setConfirm({
      title: "Reset PIN code?",
      body: `${user.name} has to set a new PIN code before opening their locked photos.`,
      action: "Reset PIN code",
      run: async () => {
        await run(() => adminUsers.update(user.id, { pinCode: null }), "PIN code reset");
      },
    });

  const restore = (user: User) =>
    setConfirm({
      title: `Restore ${user.name}?`,
      body: "Their account, photos and albums come back as they were.",
      action: "Restore",
      run: async () => {
        await run(() => adminUsers.restore(user.id), `Restored ${user.name}`);
      },
    });

  /** the day a deleted user is removed for good, after the configured delay. */
  const removalDate = (user: User) => {
    if (!user.deletedAt) return "";
    const date = new Date(Date.parse(user.deletedAt) + deleteDelay() * 86_400_000);
    return date.toLocaleDateString(undefined, { dateStyle: "long" });
  };

  const isSelf = (user: User) => user.id === me()?.id;

  function Dialogs() {
    return (
      <>
        <Dialog
          open={!!editing()}
          title={editing() === "new" ? "New user" : "Edit user"}
          onClose={() => {
            setEditing(undefined);
            onEditClosed?.();
          }}
          footer={
            <button class="btn-primary py-2.5" type="submit" form="user-form" disabled={busy()}>
              {editing() === "new" ? "Create" : "Save"}
            </button>
          }
        >
          <form id="user-form" class="flex flex-col" onSubmit={save}>
            <Input label="Name" value={draft().name} onInput={(name) => patch({ name })} required />
            <Input label="Email" type="email" value={draft().email} onInput={(email) => patch({ email })} required />
            <Show when={editing() === "new"}>
              <Input
                label="Password"
                type="password"
                hint="Can stay empty when people sign in with single sign-on."
                value={draft().password}
                onInput={(password) => patch({ password })}
              />
            </Show>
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
            <Show when={editing() === "new" && features()?.email}>
              <Toggle
                label="Send welcome email"
                hint="Emails them their sign in details."
                checked={draft().notify}
                onChange={(notify) => patch({ notify })}
              />
            </Show>
            <Toggle
              label="Must change password"
              hint="Asked for a new password at their next sign in."
              checked={draft().shouldChangePassword}
              onChange={(shouldChangePassword) => patch({ shouldChangePassword })}
            />
            <Show when={editing() === "new" || !isSelf(editing() as User)}>
              <Toggle
                label="Administrator"
                hint="Can manage users and server settings."
                checked={draft().isAdmin}
                onChange={(isAdmin) => patch({ isAdmin })}
              />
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
          open={!!confirm()}
          title={confirm()?.title ?? ""}
          onClose={() => setConfirm(undefined)}
          footer={
            <>
              <button class="btn-quiet" onClick={() => setConfirm(undefined)}>
                Cancel
              </button>
              <button
                class="btn-primary py-2.5"
                disabled={busy()}
                onClick={async () => {
                  const current = confirm();
                  setConfirm(undefined);
                  await current?.run();
                }}
              >
                {confirm()?.action}
              </button>
            </>
          }
        >
          <p class="text-[15px]">{confirm()?.body}</p>
        </Dialog>

        <Dialog
          open={!!newPassword()}
          title="Temporary password"
          onClose={() => setNewPassword(undefined)}
          footer={
            <button class="btn-primary py-2.5" onClick={() => setNewPassword(undefined)}>
              Done
            </button>
          }
        >
          <p class="text-[15px]">Share it with them, it is shown only once.</p>
          <div class="mt-4 flex items-center gap-2">
            <code class="field select-all font-mono">{newPassword()}</code>
            <button
              class="btn-quiet size-10 shrink-0 px-0"
              aria-label="Copy password"
              onClick={async () => {
                await navigator.clipboard.writeText(newPassword() ?? "");
                toast("Copied");
              }}
            >
              <IconCopy class="size-5" />
            </button>
          </div>
        </Dialog>
      </>
    );
  }

  return {
    edit,
    remove: (user: User) => setRemoving(user),
    resetPassword,
    resetPin,
    restore,
    removalDate,
    isSelf,
    setDeleteDelay,
    Dialogs,
  };
}
