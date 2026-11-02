import { Title } from "@solidjs/meta";
import { revalidate, useNavigate, useParams } from "@solidjs/router";

import { userSettingsFor } from "../legacy";
import { createEffect, createMemo, createSignal, For, Loading, onSettled, Show, untrack } from "solid-js";
import IconCamera from "~icons/tabler/camera";
import IconCheck from "~icons/tabler/check";
import IconCopy from "~icons/tabler/copy";
import IconDeviceDesktop from "~icons/tabler/device-desktop";
import IconDeviceMobile from "~icons/tabler/device-mobile";
import IconKey from "~icons/tabler/key";
import IconTrash from "~icons/tabler/trash";

import { ApiError, auth, sessions, type Session, type User } from "../api";
import Alert from "../components/Alert";
import Avatar, { AVATAR_BACKGROUNDS } from "../components/Avatar";
import Dialog from "../components/Dialog";
import { USER_SETTINGS } from "../components/Sidebar";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import Toggle from "../components/Toggle";
import SharingSettings from "../people/SharingSettings";
import PasskeysSection from "../settings/Passkeys";
import { getFeatures, getMe, getPreferences, getSessions } from "../queries";
import {
  account,
  apiKeys,
  AVATAR_COLORS,
  type ApiKey,
  type AssetStatistics,
  type AuthStatus,
  formatSize,
  MEMORY_TYPES,
  type PreferencesUpdate,
  PROFILE_EXTENSIONS,
} from "../settings/api";
import { pickFiles } from "../upload/uploads";
import { setThemePreference, type ThemePreference, themePreference } from "../theme";

const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");

const relative = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
function lastActive(value: string) {
  const minutes = Math.round((new Date(value).getTime() - Date.now()) / 60_000);
  if (minutes > -2) return "Active now";
  if (minutes > -60) return `Active ${relative.format(minutes, "minute")}`;
  if (minutes > -60 * 24) return `Active ${relative.format(Math.round(minutes / 60), "hour")}`;
  return `Active ${relative.format(Math.round(minutes / (60 * 24)), "day")}`;
}

const isMobile = (session: Session) =>
  session.appVersion !== null || /ios|android/i.test(session.deviceOS) || session.deviceType.startsWith("Mobile");

/** runs a request, reporting failures as a toast. */
async function attempt<T>(task: () => Promise<T>, done?: string): Promise<T | undefined> {
  try {
    const result = await task();
    if (done) toast(done);
    return result;
  } catch (error) {
    toast(message(error));
    return undefined;
  }
}

function Card(props: { title: string; description?: string; children: import("@solidjs/web").JSX.Element }) {
  return (
    <section>
      <h2 class="section-label">{props.title}</h2>
      <div class="surface p-5 sm:p-6">
        <Show when={props.description}>
          <p class="-mt-1 mb-4 text-[14px] muted">{props.description}</p>
        </Show>
        {props.children}
      </div>
    </section>
  );
}

function Field(props: { label: string; children: import("@solidjs/web").JSX.Element; hint?: string }) {
  return (
    <label class="flex flex-col gap-1.5">
      <span class="text-[13px] font-medium">{props.label}</span>
      {props.children}
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </label>
  );
}

// account.

function AccountSection(props: { user: User }) {
  const navigate = useNavigate();
  const features = createMemo(() => getFeatures());
  const [name, setName] = createSignal(untrack(() => props.user.name));
  const [email, setEmail] = createSignal(untrack(() => props.user.email));
  const [stats, setStats] = createSignal<AssetStatistics>();
  const [busy, setBusy] = createSignal(false);
  const [manageUrl, setManageUrl] = createSignal<string>();

  onSettled(() => {
    account.statistics().then(setStats, () => {});
    account.config().then(
      (config) => setManageUrl(config.oauth?.accountManagementUrl || void 0),
      () => {},
    );
  });

  const save = async (event: SubmitEvent) => {
    event.preventDefault();
    setBusy(true);
    const changes: { name?: string; email?: string } = {};
    if (name() !== props.user.name) changes.name = name();
    if (email() !== props.user.email) changes.email = email();
    if (Object.keys(changes).length) {
      await attempt(() => account.update(changes), "Profile saved");
      revalidate(getMe.key);
    }
    setBusy(false);
  };

  const changePicture = async () => {
    const [file] = await pickFiles({ multiple: false, accept: PROFILE_EXTENSIONS });
    if (!file) return;
    await attempt(() => account.uploadPicture(file), "Profile picture updated");
    revalidate(getMe.key);
  };

  const removePicture = async () => {
    await attempt(() => account.removePicture(), "Profile picture removed");
    revalidate(getMe.key);
  };

  const setColor = async (avatarColor: (typeof AVATAR_COLORS)[number]) => {
    await attempt(() => account.update({ avatarColor }));
    revalidate(getMe.key);
  };

  const linkOAuth = () =>
    attempt(async () => {
      const { url } = await auth.oauthAuthorize(`${window.location.origin}/user-settings`);
      window.location.href = url;
    });

  const unlinkOAuth = async () => {
    await attempt(() => auth.oauthUnlink(), "Unlinked from your identity provider");
    revalidate(getMe.key);
  };

  // the provider sends us back here with a code when linking an account.
  createEffect(
    () => new URLSearchParams(window.location.search).has("code"),
    (hasCode) => {
      if (!hasCode) return;
      void attempt(async () => {
        try {
          await auth.oauthLink(window.location.href);
          revalidate(getMe.key);
        } finally {
          navigate("/user-settings", { replace: true });
        }
      }, "Linked to your identity provider");
    },
  );

  const used = () => props.user.quotaUsageInBytes ?? 0;
  const quota = () => props.user.quotaSizeInBytes;

  return (
    <>
      <section class="surface flex flex-col gap-5 p-6 sm:flex-row sm:items-center">
        <div class="flex flex-col items-start gap-2 sm:items-center">
          <button class="group relative rounded-full" aria-label="Change profile picture" onClick={changePicture}>
            <Avatar user={props.user} size={72} />
            <span class="absolute inset-0 grid place-items-center rounded-full bg-black/45 text-white opacity-0 transition group-hover:opacity-100">
              <IconCamera class="size-6" />
            </span>
          </button>
          <Show when={props.user.profileImagePath}>
            <button class="text-xs muted transition hover:text-danger" onClick={removePicture}>
              Remove photo
            </button>
          </Show>
        </div>
        <div class="min-w-0 flex-1">
          <p class="display flex items-center gap-2 text-2xl">
            {props.user.name}
            <Show when={props.user.isAdmin}>
              <span class="chip font-sans tracking-normal">Admin</span>
            </Show>
          </p>
          <p class="mt-0.5 truncate muted">{props.user.email}</p>
          <div class="mt-3 flex flex-wrap gap-2" role="radiogroup" aria-label="Avatar color">
            <For each={AVATAR_COLORS}>
              {(color) => (
                <button
                  class={[
                    "grid size-7 place-items-center rounded-full text-white ring-offset-2 ring-offset-card transition hover:scale-110 dark:ring-offset-panel",
                    AVATAR_BACKGROUNDS[color],
                    props.user.avatarColor === color && "ring-2 ring-ink dark:ring-snow",
                  ]}
                  role="radio"
                  aria-checked={props.user.avatarColor === color ? "true" : "false"}
                  aria-label={color}
                  onClick={() => setColor(color)}
                >
                  <Show when={props.user.avatarColor === color}>
                    <IconCheck class="size-4" />
                  </Show>
                </button>
              )}
            </For>
          </div>
        </div>
      </section>

      <Card title="Profile">
        <form class="flex flex-col gap-4" onSubmit={save}>
          <Field label="Name">
            <input class="field" value={name()} onInput={(e) => setName(e.currentTarget.value)} required />
          </Field>
          <Field label="Email">
            <input
              class="field"
              type="email"
              value={email()}
              onInput={(e) => setEmail(e.currentTarget.value)}
              required
            />
          </Field>
          <div class="flex justify-end">
            <button
              class="btn-primary py-2.5"
              disabled={busy() || (name() === props.user.name && email() === props.user.email)}
            >
              Save
            </button>
          </div>
        </form>
      </Card>

      <Card title="Storage">
        <div class="flex flex-col gap-3">
          <Show when={quota()}>
            <div class="h-2 overflow-hidden rounded-full bg-well dark:bg-panel-raised">
              <div
                class="h-full rounded-full bg-grape dark:bg-wisteria"
                style={{ width: `${Math.min(100, (used() / quota()!) * 100)}%` }}
              />
            </div>
          </Show>
          <p class="text-[15px]">
            {formatSize(used())} used{quota() ? ` of ${formatSize(quota()!)}` : ""}
          </p>
          <Show when={stats()}>
            {(stats) => (
              <p class="text-[14px] muted">
                {stats().images.toLocaleString()} photos and {stats().videos.toLocaleString()} videos in your timeline
                and archive.
              </p>
            )}
          </Show>
          <Show when={props.user.storageLabel}>
            <p class="text-[13px] muted">Storage label: {props.user.storageLabel}</p>
          </Show>
        </div>
      </Card>

      <Show when={features().oauth}>
        <section>
          <h2 class="section-label">Sign in</h2>
          <div class="list-card">
            <div class="list-row">
              <span class="tile bg-amethyst/12 text-grape dark:(bg-wisteria/12 text-wisteria)">
                <IconKey class="size-5" />
              </span>
              <div class="min-w-0 flex-1">
                <p class="font-medium">Single sign-on</p>
                <p class="text-[13px] muted">
                  {props.user.oauthId ? "Linked to your identity provider." : "Not linked yet."}
                </p>
              </div>
              <Show
                when={props.user.oauthId}
                fallback={
                  <button class="btn-quiet" onClick={linkOAuth}>
                    Link
                  </button>
                }
              >
                <Show when={manageUrl()}>
                  {(url) => (
                    <a class="btn-quiet" href={url()} target="_blank" rel="noreferrer">
                      Manage account
                    </a>
                  )}
                </Show>
                <button class="btn-danger" onClick={unlinkOAuth}>
                  Unlink
                </button>
              </Show>
            </div>
          </div>
        </section>
      </Show>
    </>
  );
}

// password and pin code.

function SecuritySection() {
  const [status, setStatus] = createSignal<AuthStatus>();
  const [current, setCurrent] = createSignal("");
  const [next, setNext] = createSignal("");
  const [confirm, setConfirm] = createSignal("");
  const [signOut, setSignOut] = createSignal(true);
  const [pin, setPin] = createSignal("");
  const [newPin, setNewPin] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  const load = () => account.status().then(setStatus, () => {});
  onSettled(() => {
    void load();
  });

  const changePassword = async (event: SubmitEvent) => {
    event.preventDefault();
    if (next() !== confirm()) return toast("The new passwords do not match");
    setBusy(true);
    const done = await attempt(() => account.changePassword(current(), next(), signOut()), "Password changed");
    setBusy(false);
    if (done) {
      setCurrent("");
      setNext("");
      setConfirm("");
      revalidate(getSessions.key);
    }
  };

  const savePin = async (event: SubmitEvent) => {
    event.preventDefault();
    setBusy(true);
    const done = status()?.pinCode
      ? await attempt(() => account.changePin({ pinCode: pin() }, newPin()), "PIN code changed")
      : await attempt(() => account.setupPin(newPin()), "PIN code set");
    setBusy(false);
    if (done !== undefined) {
      setPin("");
      setNewPin("");
      void load();
    }
  };

  const removePin = async () => {
    setBusy(true);
    const done = await attempt(() => account.resetPin({ pinCode: pin() }), "PIN code removed");
    setBusy(false);
    if (done !== undefined) {
      setPin("");
      void load();
    }
  };

  const digits = (value: string) => value.replace(/\D/g, "").slice(0, 6);

  return (
    <Show when={status()} fallback={<Spinner />}>
      {(status) => (
        <>
          <Show
            when={status().password}
            fallback={
              <Card title="Password">
                <p class="text-[14px] muted">
                  You sign in through your identity provider, this account has no password.
                </p>
              </Card>
            }
          >
            <Card title="Password">
              <form class="flex flex-col gap-4" onSubmit={changePassword}>
                <Field label="Current password">
                  <input
                    class="field"
                    type="password"
                    autocomplete="current-password"
                    value={current()}
                    onInput={(e) => setCurrent(e.currentTarget.value)}
                    required
                  />
                </Field>
                <Field label="New password" hint="At least 8 characters.">
                  <input
                    class="field"
                    type="password"
                    autocomplete="new-password"
                    minlength={8}
                    value={next()}
                    onInput={(e) => setNext(e.currentTarget.value)}
                    required
                  />
                </Field>
                <Field label="Confirm new password">
                  <input
                    class="field"
                    type="password"
                    autocomplete="new-password"
                    value={confirm()}
                    onInput={(e) => setConfirm(e.currentTarget.value)}
                    required
                  />
                </Field>
                <Toggle
                  label="Sign out of other devices"
                  hint="Every other session has to sign in again."
                  checked={signOut()}
                  onChange={setSignOut}
                />
                <div class="flex justify-end">
                  <button class="btn-primary py-2.5" disabled={busy()}>
                    Change password
                  </button>
                </div>
              </form>
            </Card>
          </Show>

          <Card title="PIN code" description="The PIN code protects your locked photos and confirms sensitive changes.">
            <form class="flex flex-col gap-4" onSubmit={savePin}>
              <Show when={status().pinCode}>
                <Field label="Current PIN code">
                  <input
                    class="field tracking-[0.4em]"
                    inputmode="numeric"
                    autocomplete="off"
                    value={pin()}
                    onInput={(e) => setPin(digits(e.currentTarget.value))}
                    required
                  />
                </Field>
              </Show>
              <Field label={status().pinCode ? "New PIN code" : "PIN code"} hint="Six digits.">
                <input
                  class="field tracking-[0.4em]"
                  inputmode="numeric"
                  autocomplete="off"
                  value={newPin()}
                  onInput={(e) => setNewPin(digits(e.currentTarget.value))}
                  required={!status().pinCode}
                />
              </Field>
              <div class="flex flex-wrap justify-end gap-2">
                <Show when={status().pinCode}>
                  <button type="button" class="btn-danger" disabled={busy() || pin().length !== 6} onClick={removePin}>
                    Remove PIN code
                  </button>
                </Show>
                <button
                  class="btn-primary py-2.5"
                  disabled={busy() || newPin().length !== 6 || (status().pinCode && pin().length !== 6)}
                >
                  {status().pinCode ? "Change PIN code" : "Set PIN code"}
                </button>
              </div>
            </form>
          </Card>
        </>
      )}
    </Show>
  );
}

// devices.

function SessionRow(props: { session: Session; onRemove: (id: string) => void }) {
  const name = () =>
    [props.session.deviceType || "Unknown device", props.session.deviceOS].filter(Boolean).join(" on ");
  return (
    <li class="list-row">
      <span class="tile bg-well muted dark:bg-panel-raised">
        <Show when={isMobile(props.session)} fallback={<IconDeviceDesktop class="size-5" />}>
          <IconDeviceMobile class="size-5" />
        </Show>
      </span>
      <div class="min-w-0 flex-1">
        <p class="flex flex-wrap items-center gap-2 font-medium">
          {name()}
          <Show when={props.session.current}>
            <span class="chip">This device</span>
          </Show>
        </p>
        <p class="text-[13px] muted">
          {props.session.current ? "Active now" : lastActive(props.session.updatedAt)}
          {props.session.appVersion ? `, app ${props.session.appVersion}` : ""}
        </p>
      </div>
      <Show when={!props.session.current}>
        <button class="btn-danger" onClick={() => props.onRemove(props.session.id)}>
          Sign out
        </button>
      </Show>
    </li>
  );
}

function DevicesSection() {
  const list = createMemo(() => getSessions());
  const remove = async (id: string) => {
    await attempt(() => sessions.remove(id), "Signed out");
    revalidate(getSessions.key);
  };
  const removeOthers = async () => {
    await attempt(() => sessions.removeOthers(), "Signed out of other devices");
    revalidate(getSessions.key);
  };
  return (
    <section>
      <h2 class="section-label">Signed in devices</h2>
      <ul class="list-card">
        <For each={list()}>{(session) => <SessionRow session={session} onRemove={remove} />}</For>
      </ul>
      <Show when={list().length > 1}>
        <button class="btn-danger ml-2 mt-3" onClick={removeOthers}>
          Sign out of all other devices
        </button>
      </Show>
    </section>
  );
}

// api keys.

function ApiKeysSection() {
  const [keys, setKeys] = createSignal<ApiKey[]>();
  const [creating, setCreating] = createSignal(false);
  const [name, setName] = createSignal("");
  const [secret, setSecret] = createSignal<string>();
  const [editing, setEditing] = createSignal<ApiKey>();

  const load = () =>
    apiKeys.list().then(
      (list) => setKeys([...list].sort((a, b) => b.createdAt.localeCompare(a.createdAt))),
      () => setKeys([]),
    );
  onSettled(() => {
    void load();
  });

  const create = async () => {
    const created = await attempt(() => apiKeys.create(name().trim() || "API key"));
    setCreating(false);
    setName("");
    if (created) {
      setSecret(created.secret);
      void load();
    }
  };

  const rename = async () => {
    const key = editing();
    if (!key) return;
    await attempt(() => apiKeys.rename(key.id, name().trim() || key.name), "API key renamed");
    setEditing(undefined);
    setName("");
    void load();
  };

  const remove = async (key: ApiKey) => {
    if (!confirm(`Delete the API key "${key.name}"? Apps using it stop working.`)) return;
    await attempt(() => apiKeys.remove(key.id), "API key deleted");
    void load();
  };

  return (
    <section>
      <div class="flex items-end justify-between px-1 pb-2">
        <h2 class="text-[13px] font-medium muted">API keys</h2>
        <button class="btn-quiet" onClick={() => setCreating(true)}>
          New API key
        </button>
      </div>
      <Show when={keys()} fallback={<Spinner />}>
        {(list) => (
          <Show
            when={list().length}
            fallback={
              <div class="surface p-6 text-[14px] muted">
                No API keys yet. Apps and scripts use them to reach your library.
              </div>
            }
          >
            <ul class="list-card">
              <For each={list()}>
                {(key) => (
                  <li class="list-row">
                    <span class="tile bg-well muted dark:bg-panel-raised">
                      <IconKey class="size-5" />
                    </span>
                    <div class="min-w-0 flex-1">
                      <p class="truncate font-medium">{key.name}</p>
                      <p class="text-[13px] muted">
                        Created {new Date(key.createdAt).toLocaleDateString(undefined, { dateStyle: "medium" })},{" "}
                        {key.permissions.includes("all") ? "full access" : `${key.permissions.length} permissions`}
                      </p>
                    </div>
                    <button
                      class="btn-quiet"
                      onClick={() => {
                        setName(key.name);
                        setEditing(key);
                      }}
                    >
                      Rename
                    </button>
                    <button
                      class="btn-danger size-9 px-0"
                      aria-label={`Delete ${key.name}`}
                      onClick={() => remove(key)}
                    >
                      <IconTrash class="size-4.5" />
                    </button>
                  </li>
                )}
              </For>
            </ul>
          </Show>
        )}
      </Show>

      <Dialog
        open={creating() || !!editing()}
        title={editing() ? "Rename API key" : "New API key"}
        onClose={() => {
          setCreating(false);
          setEditing(undefined);
          setName("");
        }}
        footer={
          <button class="btn-primary py-2.5" onClick={() => (editing() ? rename() : create())}>
            {editing() ? "Rename" : "Create"}
          </button>
        }
      >
        <Field label="Name" hint={editing() ? undefined : "The key gets full access to your account."}>
          <input class="field" value={name()} placeholder="My script" onInput={(e) => setName(e.currentTarget.value)} />
        </Field>
      </Dialog>

      <Dialog open={!!secret()} title="Your new API key" onClose={() => setSecret(undefined)}>
        <p class="text-[14px] muted">Copy it now, it is shown only once.</p>
        <div class="mt-3 flex items-center gap-2">
          <code class="field select-all overflow-x-auto whitespace-nowrap font-mono text-[13px]">{secret()}</code>
          <button
            class="btn-quiet size-10 shrink-0 px-0"
            aria-label="Copy the key"
            onClick={() => navigator.clipboard.writeText(secret() ?? "").then(() => toast("Copied"))}
          >
            <IconCopy class="size-5" />
          </button>
        </div>
      </Dialog>
    </section>
  );
}

// preferences.

/** gallery's `NotificationsSettings`: which emails the user gets. */
function NotificationsSection() {
  const preferences = createMemo(() => getPreferences());
  const update = async (changes: PreferencesUpdate) => {
    await attempt(() => account.updatePreferences(changes), "Preferences saved");
    revalidate(getPreferences.key);
  };
  const email = () => preferences().emailNotifications;

  return (
    <Card
      title="Email notifications"
      description="Emails are only sent once an administrator sets up email for the server."
    >
      <Toggle
        label="Enable"
        hint="Enable email notifications."
        checked={email().enabled}
        onChange={(enabled) => update({ emailNotifications: { enabled } })}
      />
      <Toggle
        label="Album added"
        hint="Receive an email notification when you are added to a shared album."
        checked={email().albumInvite}
        disabled={!email().enabled}
        onChange={(albumInvite) => update({ emailNotifications: { albumInvite } })}
      />
      <Toggle
        label="Album updated"
        hint="Receive an email notification when a shared album has new assets."
        checked={email().albumUpdate}
        disabled={!email().enabled}
        onChange={(albumUpdate) => update({ emailNotifications: { albumUpdate } })}
      />
    </Card>
  );
}

function PreferencesSection() {
  const preferences = createMemo(() => getPreferences());
  const update = async (changes: PreferencesUpdate) => {
    await attempt(() => account.updatePreferences(changes), "Preferences saved");
    revalidate(getPreferences.key);
  };
  const GIB = 1024 ** 3;

  return (
    <>
      <Card title="Theme" description="Kept in this browser, shift+t switches between light and dark anywhere.">
        <Field label="Color theme">
          <select
            class="field max-w-60"
            value={themePreference()}
            onChange={(e) => setThemePreference(e.currentTarget.value as ThemePreference)}
          >
            <option value="system">Same as the system</option>
            <option value="light">Light</option>
            <option value="dark">Dark</option>
          </select>
        </Field>
      </Card>

      <Card title="Sidebar" description="Pages to show in the sidebar, the others stay reachable from Explore.">
        <Toggle
          label="Memories"
          hint="Moments from past years."
          checked={preferences().memories.sidebarWeb}
          onChange={(sidebarWeb) => update({ memories: { sidebarWeb } })}
        />
        <Toggle
          label="People"
          hint="Everyone recognised in your photos."
          checked={preferences().people.sidebarWeb}
          onChange={(sidebarWeb) => update({ people: { sidebarWeb } })}
        />
        <Toggle
          label="Shared links"
          hint="Links you created to share photos."
          checked={preferences().sharedLinks.sidebarWeb}
          onChange={(sidebarWeb) => update({ sharedLinks: { sidebarWeb } })}
        />
        <Toggle
          label="Recently added"
          hint="Photos by the date they were uploaded."
          checked={preferences().recentlyAdded.sidebarWeb}
          onChange={(sidebarWeb) => update({ recentlyAdded: { sidebarWeb } })}
        />
      </Card>

      <Card title="Memories">
        <Toggle
          label="Show memories"
          hint="Memories on Explore, the memories page and the sidebar."
          checked={preferences().memories.enabled}
          onChange={(enabled) => update({ memories: { enabled } })}
        />
        <div class="py-2.5">
          <Field label="Seconds per photo" hint="How long a photo stays up when a memory plays.">
            <input
              class="field max-w-32"
              type="number"
              min="1"
              value={preferences().memories.duration}
              onChange={(e) => {
                const duration = Number(e.currentTarget.value);
                if (Number.isInteger(duration) && duration >= 1) void update({ memories: { duration } });
              }}
            />
          </Field>
        </div>
        <p class="pb-1 pt-3 text-[13px] font-medium">Kinds of memories</p>
        <For each={MEMORY_TYPES}>
          {(type) => (
            <Toggle
              label={type.label}
              hint={type.description}
              checked={preferences().memories.types[type.key] ?? true}
              onChange={(enabled) => update({ memories: { types: { [type.key]: enabled } } })}
            />
          )}
        </For>
      </Card>

      <Card title="People">
        <Field
          label="Faces before someone shows up"
          hint="People with fewer recognised faces stay out of the people page."
        >
          <input
            class="field max-w-32"
            type="number"
            min="1"
            value={preferences().people.minimumFaces ?? 3}
            onChange={(e) => {
              const minimumFaces = Number(e.currentTarget.value);
              if (Number.isInteger(minimumFaces) && minimumFaces >= 1) void update({ people: { minimumFaces } });
            }}
          />
        </Field>
        <div class="pt-4">
          <Field
            label="Name and birthday changes"
            hint={
              preferences().people.updateStrategy === "self"
                ? "Changing a shared person only changes your own copy."
                : "Changing a shared person also changes it for owners who let you edit it."
            }
          >
            <select
              class="field max-w-60"
              value={preferences().people.updateStrategy ?? "everyone"}
              onChange={(e) => update({ people: { updateStrategy: e.currentTarget.value as "everyone" | "self" } })}
            >
              <option value="everyone">Everyone with shared access</option>
              <option value="self">Only me</option>
            </select>
          </Field>
        </div>
      </Card>

      <Card title="Albums">
        <Field label="Order of new albums">
          <select
            class="field max-w-60"
            value={preferences().albums.defaultAssetOrder}
            onChange={(e) => update({ albums: { defaultAssetOrder: e.currentTarget.value as "asc" | "desc" } })}
          >
            <option value="desc">Newest first</option>
            <option value="asc">Oldest first</option>
          </select>
        </Field>
      </Card>

      <Card title="Downloads">
        <Field label="Largest archive" hint="Bigger downloads are split into several zip files.">
          <select
            class="field max-w-60"
            value={String(preferences().download.archiveSize)}
            onChange={(e) => update({ download: { archiveSize: Number(e.currentTarget.value) } })}
          >
            <For each={[1, 2, 4, 8, 16, 32]}>{(size) => <option value={String(size * GIB)}>{size} GB</option>}</For>
            <Show when={![1, 2, 4, 8, 16, 32].includes(preferences().download.archiveSize / GIB)}>
              <option value={String(preferences().download.archiveSize)}>
                {formatSize(preferences().download.archiveSize)}
              </option>
            </Show>
          </select>
        </Field>
      </Card>
    </>
  );
}

export default function UserSettings() {
  const params = useParams<{ section?: string }>();
  const navigate = useNavigate();
  // gallery's `?isOpen=notifications` and friends open the matching section.
  const opened = userSettingsFor(new URLSearchParams(window.location.search));
  if (!untrack(() => params.section) && opened) navigate(opened, { replace: true });
  const user = createMemo(() => getMe());
  const section = () => params.section ?? "account";
  const current = () =>
    USER_SETTINGS.find(
      (item) => item.href === (section() === "account" ? "/user-settings" : `/user-settings/${section()}`),
    );

  return (
    <div class="mx-auto flex max-w-2xl flex-col gap-8">
      <Title>{`${current()?.label ?? "Settings"} · Settings · Imora`}</Title>
      <div class="flex flex-col gap-4">
        <h1 class="display px-1 text-4xl">Settings</h1>
        <nav
          class="-mx-1 flex gap-1 overflow-x-auto px-1 pb-1 [scrollbar-width:none] lg:hidden"
          aria-label="Settings sections"
        >
          <For each={USER_SETTINGS}>
            {(item) => (
              <a class="nav-link shrink-0" href={item.href} data-current={current()?.href === item.href || undefined}>
                {item.label}
              </a>
            )}
          </For>
        </nav>
      </div>

      <Loading fallback={<Spinner />}>
        <Show when={user()}>
          {(user) => (
            <Show when={current()} fallback={<Alert message="This settings page does not exist." />}>
              <Show when={section() === "account"}>
                <AccountSection user={user()} />
              </Show>
              <Show when={section() === "security"}>
                <SecuritySection />
                <PasskeysSection />
              </Show>
              <Show when={section() === "devices"}>
                <DevicesSection />
              </Show>
              <Show when={section() === "api-keys"}>
                <ApiKeysSection />
              </Show>
              <Show when={section() === "notifications"}>
                <NotificationsSection />
              </Show>
              <Show when={section() === "preferences"}>
                <PreferencesSection />
              </Show>
              <Show when={section() === "sharing"}>
                <SharingSettings />
              </Show>
            </Show>
          )}
        </Show>
      </Loading>
    </div>
  );
}
