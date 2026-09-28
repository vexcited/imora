import { Title } from "@solidjs/meta";
import { revalidate, useNavigate, useParams } from "@solidjs/router";

import { adminSettingsFor } from "../legacy";
import type { JSX } from "@solidjs/web";
import { createEffect, createMemo, createSignal, For, Loading, onSettled, Show } from "solid-js";

import { ApiError } from "../api";
import { type SystemConfig, systemConfig } from "../admin/api";
import Alert from "../components/Alert";
import ConfirmDialog from "../components/ConfirmDialog";
import StorageTemplate, { type StorageTemplateValue, templateOptions } from "../admin/StorageTemplate";
import Dialog from "../components/Dialog";
import { ADMIN_SETTINGS } from "../components/Sidebar";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import Toggle from "../components/Toggle";
import { notificationAdmin } from "../notifications/api";
import { getFeatures, getMe, getServerConfig } from "../queries";
import { MEMORY_TYPES } from "../settings/api";

const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");
const GIB = 1024 ** 3;

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Section = {
  key: string;
  paths: string[];
  render: (draft: SystemConfig, set: (path: string, value: any) => void, save: () => Promise<void>) => JSX.Element;
};

const get = (config: SystemConfig, path: string) => path.split(".").reduce((value, key) => value?.[key], config);

function Text(props: {
  label: string;
  hint?: string;
  value: string;
  onChange: (value: string) => void;
  type?: string;
  placeholder?: string;
}) {
  return (
    <label class="flex flex-col gap-1.5 py-2">
      <span class="text-[13px] font-medium">{props.label}</span>
      <input
        class="field"
        type={props.type ?? "text"}
        value={props.value ?? ""}
        placeholder={props.placeholder}
        onInput={(e) => props.onChange(e.currentTarget.value)}
      />
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </label>
  );
}

function NumberField(props: {
  label: string;
  hint?: string;
  value: number | null;
  onChange: (value: number | null) => void;
  nullable?: boolean;
  min?: number;
}) {
  return (
    <label class="flex flex-col gap-1.5 py-2">
      <span class="text-[13px] font-medium">{props.label}</span>
      <input
        class="field max-w-48"
        type="number"
        min={props.min}
        value={props.value ?? ""}
        onInput={(e) => {
          const raw = e.currentTarget.value.trim();
          props.onChange(raw === "" && props.nullable ? null : Number(raw));
        }}
      />
      <Show when={props.hint}>
        <span class="text-[12px] muted">{props.hint}</span>
      </Show>
    </label>
  );
}

function Select(props: {
  label: string;
  value: string;
  options: [string, string][];
  onChange: (value: string) => void;
}) {
  return (
    <label class="flex flex-col gap-1.5 py-2">
      <span class="text-[13px] font-medium">{props.label}</span>
      <select class="field max-w-72" value={props.value} onChange={(e) => props.onChange(e.currentTarget.value)}>
        <For each={props.options}>{([value, label]) => <option value={value}>{label}</option>}</For>
      </select>
    </label>
  );
}

function StorageTemplateSection(props: {
  value: StorageTemplateValue;
  onChange: (value: StorageTemplateValue) => void;
}) {
  const options = createMemo(() => templateOptions());
  const me = createMemo(() => getMe());
  return (
    <StorageTemplate
      value={props.value}
      onChange={props.onChange}
      options={options()}
      label={me()?.storageLabel || me()?.id || ""}
      userId={me()?.id ?? ""}
    />
  );
}

/** gallery's "Unlink all OAuth accounts", saved at once rather than with the section. */
function UnlinkAllOAuth() {
  const [asking, setAsking] = createSignal(false);
  return (
    <div class="flex flex-wrap items-center justify-between gap-3 border-t border-black/6 py-3 dark:border-white/8">
      <div class="min-w-0">
        <p class="text-[15px]">Unlink all OAuth accounts</p>
        <p class="text-[13px] muted">Remember to unlink all OAuth accounts before migrating to a new provider.</p>
      </div>
      <button class="btn-secondary" onClick={() => setAsking(true)}>
        Unlink all
      </button>
      <ConfirmDialog
        open={asking()}
        title="Unlink all OAuth accounts"
        confirm="Unlink all"
        danger
        onClose={() => setAsking(false)}
        onConfirm={async () => {
          try {
            await systemConfig.unlinkAllOAuth();
            toast("Unlinked all OAuth accounts");
            setAsking(false);
            revalidate(getMe.key);
          } catch (error) {
            toast((error as Error).message);
          }
        }}
      >
        Are you sure you want to unlink all OAuth accounts? This will reset the OAuth ID for each user and cannot be
        undone.
      </ConfirmDialog>
    </div>
  );
}

function Group(props: { title: string; description?: string; children: JSX.Element }) {
  return (
    <section>
      <h2 class="section-label">{props.title}</h2>
      <div class="surface px-5 py-3 sm:px-6">
        <Show when={props.description}>
          <p class="pb-1 pt-2 text-[14px] muted">{props.description}</p>
        </Show>
        {props.children}
      </div>
    </section>
  );
}

/** gallery's `TestEmail` action: sends with the settings being edited, then saves them. */
function TestEmail(props: { draft: SystemConfig; save: () => Promise<void> }) {
  const me = createMemo(() => getMe());
  const [busy, setBusy] = createSignal(false);
  const send = async () => {
    setBusy(true);
    try {
      const smtp = props.draft.notifications.smtp;
      await notificationAdmin.testEmail({ ...smtp, replyTo: smtp.from });
      await props.save();
      // after the save, whose own toast would replace this one.
      toast(`A test email has been sent to ${me()?.email}. Please check your inbox.`);
    } catch (e) {
      toast(e instanceof ApiError ? `Failed to send test email, check your values (${e.message})` : message(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div class="flex justify-end pb-2 pt-3">
      <button
        class="btn-secondary px-4 py-2 text-sm"
        disabled={busy() || !props.draft.notifications.smtp.enabled}
        onClick={send}
      >
        Send test email and save
      </button>
    </div>
  );
}

/** one custom email template, its tags and a preview rendered by the server. */
function TemplateField(props: {
  label: string;
  name: "welcome" | "album-invite" | "album-update";
  tags: string[];
  value: string;
  disabled: boolean;
  onChange: (value: string) => void;
}) {
  const [html, setHtml] = createSignal<string>();
  const preview = async () => {
    try {
      setHtml((await notificationAdmin.preview(props.name, props.value)).html);
    } catch (e) {
      toast(message(e));
    }
  };
  return (
    <div class="flex flex-col gap-1.5 py-3">
      <div class="flex items-center justify-between gap-3">
        <span class="text-[13px] font-medium">{props.label}</span>
        <button class="btn-quiet" onClick={preview}>
          Preview
        </button>
      </div>
      <textarea
        class="field min-h-28 font-mono text-[13px]"
        value={props.value ?? ""}
        disabled={props.disabled}
        placeholder="Empty uses the default email."
        onInput={(e) => props.onChange(e.currentTarget.value)}
      />
      <span class="text-[12px] muted">
        You can use the following variables in your template: {props.tags.map((tag) => `{${tag}}`).join(", ")}.
      </span>
      <Dialog open={html() !== undefined} title={`${props.label} preview`} wide onClose={() => setHtml(undefined)}>
        <iframe
          class="h-[60vh] w-full rounded-xl border border-hairline bg-white dark:border-hairline-dark"
          sandbox=""
          srcdoc={html()}
          title={`${props.label} preview`}
        />
      </Dialog>
    </div>
  );
}

/** `getAdminAvailableMemoryTypeKeys` for one type: the switch, else the legacy flag, else on. */
function memoryTypeOn(config: SystemConfig, key: string) {
  const explicit = config.memories.types?.[key];
  if (explicit !== undefined) return explicit;
  if (key === "birthday" && config.memories.birthday !== undefined) return config.memories.birthday;
  if (key === "recent_trip" && config.memories.recentTrips !== undefined) return config.memories.recentTrips;
  return true;
}

/** gallery's `JobSettings` queues, external libraries left out. */
const JOB_QUEUES: [string, string][] = [
  ["thumbnailGeneration", "Generate thumbnails"],
  ["metadataExtraction", "Extract metadata"],
  ["sidecar", "Sidecar metadata"],
  ["smartSearch", "Smart search"],
  ["faceDetection", "Face detection"],
  ["facialRecognition", "Facial recognition"],
  ["peopleBackfill", "People identity maintenance"],
  ["videoConversion", "Transcode videos"],
  ["storageTemplateMigration", "Storage template migration"],
  ["migration", "Migration"],
  ["ocr", "OCR"],
  ["petDetection", "Pet detection"],
  ["petRecognition", "Pet recognition"],
  ["classification", "Auto-classification"],
];

const SECTIONS: Section[] = [
  {
    key: "authentication",
    paths: ["passwordLogin", "oauth"],
    render: (c, set) => (
      <>
        <Group title="Password">
          <Toggle
            label="Sign in with a password"
            hint="Turn it off to only allow single sign-on."
            checked={c.passwordLogin.enabled}
            onChange={(v) => set("passwordLogin.enabled", v)}
          />
        </Group>
        <Group title="Single sign-on" description="Sign in through an OpenID Connect provider.">
          <Toggle
            label="Enabled"
            hint="Shows the single sign-on button on the sign in page."
            checked={c.oauth.enabled}
            onChange={(v) => set("oauth.enabled", v)}
          />
          <Text
            label="Issuer URL"
            value={c.oauth.issuerUrl}
            placeholder="https://sso.example.com"
            onChange={(v) => set("oauth.issuerUrl", v)}
          />
          <Text label="Client ID" value={c.oauth.clientId} onChange={(v) => set("oauth.clientId", v)} />
          <Text
            label="Client secret"
            type="password"
            value={c.oauth.clientSecret}
            onChange={(v) => set("oauth.clientSecret", v)}
          />
          <Select
            label="Client authentication"
            value={c.oauth.tokenEndpointAuthMethod}
            options={[
              ["client_secret_post", "Secret in the request body"],
              ["client_secret_basic", "Secret in basic auth"],
            ]}
            onChange={(v) => set("oauth.tokenEndpointAuthMethod", v)}
          />
          <Text label="Scope" value={c.oauth.scope} onChange={(v) => set("oauth.scope", v)} />
          <Text
            label="Prompt"
            hint="Like select_account, login or consent, empty for none."
            value={c.oauth.prompt}
            onChange={(v) => set("oauth.prompt", v)}
          />
          <Text
            label="ID token signing algorithm"
            value={c.oauth.signingAlgorithm}
            onChange={(v) => set("oauth.signingAlgorithm", v)}
          />
          <Text
            label="Userinfo signing algorithm"
            value={c.oauth.profileSigningAlgorithm}
            onChange={(v) => set("oauth.profileSigningAlgorithm", v)}
          />
          <NumberField
            label="Timeout in milliseconds"
            min={1}
            value={c.oauth.timeout}
            onChange={(v) => set("oauth.timeout", v)}
          />
          <Text label="Button text" value={c.oauth.buttonText} onChange={(v) => set("oauth.buttonText", v)} />
          <Toggle
            label="Sign in automatically"
            hint="Skip the sign in page and go straight to the provider."
            checked={c.oauth.autoLaunch}
            onChange={(v) => set("oauth.autoLaunch", v)}
          />
          <Toggle
            label="Create accounts"
            hint="People without an account get one on their first sign in."
            checked={c.oauth.autoRegister}
            onChange={(v) => set("oauth.autoRegister", v)}
          />
          <NumberField
            label="Default quota in GB"
            hint="For accounts created on sign in, empty for no limit."
            nullable
            min={0}
            value={c.oauth.defaultStorageQuota === null ? null : c.oauth.defaultStorageQuota / GIB}
            onChange={(v) => set("oauth.defaultStorageQuota", v === null ? null : Math.round(v * GIB))}
          />
          <Text
            label="Storage label claim"
            value={c.oauth.storageLabelClaim}
            onChange={(v) => set("oauth.storageLabelClaim", v)}
          />
          <Text
            label="Storage quota claim"
            value={c.oauth.storageQuotaClaim}
            onChange={(v) => set("oauth.storageQuotaClaim", v)}
          />
          <Text
            label="Role claim"
            hint="A claim of admin or user sets the account role."
            value={c.oauth.roleClaim}
            onChange={(v) => set("oauth.roleClaim", v)}
          />
          <Text
            label="End session endpoint"
            hint="Where signing out sends people, empty to use the provider's."
            value={c.oauth.endSessionEndpoint}
            onChange={(v) => set("oauth.endSessionEndpoint", v)}
          />
          <Text
            label="Account management URL"
            value={c.oauth.accountManagementUrl ?? ""}
            onChange={(v) => set("oauth.accountManagementUrl", v)}
          />
          <Toggle
            label="Override the mobile redirect"
            hint="For providers that refuse the app's own redirect."
            checked={c.oauth.mobileOverrideEnabled}
            onChange={(v) => set("oauth.mobileOverrideEnabled", v)}
          />
          <Show when={c.oauth.mobileOverrideEnabled}>
            <Text
              label="Mobile redirect URI"
              value={c.oauth.mobileRedirectUri}
              onChange={(v) => set("oauth.mobileRedirectUri", v)}
            />
          </Show>
          <Toggle
            label="Allow insecure requests"
            hint="Lets the provider be reached over plain http."
            checked={c.oauth.allowInsecureRequests}
            onChange={(v) => set("oauth.allowInsecureRequests", v)}
          />
          <UnlinkAllOAuth />
        </Group>
      </>
    ),
  },
  {
    key: "jobs",
    paths: ["job"],
    render: (c, set) => (
      <Group title="Job concurrency" description="How many jobs of each queue run at the same time.">
        <For each={JOB_QUEUES}>
          {([queue, title]) => (
            <Show
              when={c.job[queue]}
              fallback={
                <label class="flex flex-col gap-1.5 py-2" title="This job is not concurrency-safe.">
                  <span class="text-[13px] font-medium">{title} concurrency</span>
                  <input class="field max-w-48" type="number" value={1} disabled />
                  <span class="text-[12px] muted">This job is not concurrency-safe.</span>
                </label>
              }
            >
              <NumberField
                label={`${title} concurrency`}
                min={1}
                value={c.job[queue].concurrency}
                onChange={(v) => set(`job.${queue}.concurrency`, v)}
              />
            </Show>
          )}
        </For>
      </Group>
    ),
  },
  {
    key: "server",
    paths: ["server.externalDomain", "server.loginPageMessage", "server.publicUsers"],
    render: (c, set) => (
      <Group title="Server">
        <Text
          label="External domain"
          hint="The address shared links point to, empty to use the one people browse to."
          value={c.server.externalDomain}
          placeholder="https://photos.example.com"
          onChange={(v) => set("server.externalDomain", v)}
        />
        <Text
          label="Sign in page message"
          hint="Shown under the sign in form."
          value={c.server.loginPageMessage}
          onChange={(v) => set("server.loginPageMessage", v)}
        />
        <Toggle
          label="Public users"
          hint="Everyone can see the list of users, to share albums with them."
          checked={c.server.publicUsers}
          onChange={(v) => set("server.publicUsers", v)}
        />
      </Group>
    ),
  },
  {
    key: "storage-template",
    paths: ["storageTemplate"],
    render: (c, set) => (
      <Group title="Storage template">
        <p class="pt-2 text-[14px] muted">
          Organizes the files of new uploads into folders built from the template, like Gallery's storage template.
        </p>
        <Loading fallback={<Spinner />}>
          <StorageTemplateSection value={c.storageTemplate} onChange={(v) => set("storageTemplate", v)} />
        </Loading>
      </Group>
    ),
  },
  {
    key: "email",
    paths: ["notifications.smtp"],
    render: (c, set, save) => {
      const off = () => !c.notifications.smtp.enabled;
      return (
        <Group title="Email" description="Settings for sending email notifications.">
          <Toggle
            label="Enable email notifications"
            hint="Album invites, new photos in shared albums and welcome emails are sent by email."
            checked={c.notifications.smtp.enabled}
            onChange={(v) => set("notifications.smtp.enabled", v)}
          />
          <fieldset disabled={off()} class={off() ? "opacity-60" : undefined}>
            <Text
              label="Host"
              hint="Host of the email server, for example smtp.example.com."
              value={c.notifications.smtp.transport.host}
              onChange={(v) => set("notifications.smtp.transport.host", v)}
            />
            <NumberField
              label="Port"
              hint="Port of the email server, for example 25, 465 or 587."
              min={0}
              value={c.notifications.smtp.transport.port}
              onChange={(v) => set("notifications.smtp.transport.port", v)}
            />
            <Text
              label="Username"
              hint="Username to use when authenticating with the email server."
              value={c.notifications.smtp.transport.username}
              onChange={(v) => set("notifications.smtp.transport.username", v)}
            />
            <Text
              label="Password"
              type="password"
              hint="Password to use when authenticating with the email server."
              value={c.notifications.smtp.transport.password}
              onChange={(v) => set("notifications.smtp.transport.password", v)}
            />
            <Toggle
              label="SMTPS"
              hint="Use SMTPS, SMTP over TLS."
              checked={c.notifications.smtp.transport.secure}
              onChange={(v) => set("notifications.smtp.transport.secure", v)}
            />
            <Toggle
              label="Ignore certificate errors"
              hint="Ignore TLS certificate validation errors, not recommended."
              checked={c.notifications.smtp.transport.ignoreCert}
              onChange={(v) => set("notifications.smtp.transport.ignoreCert", v)}
            />
            <Text
              label="From address"
              hint={
                'Sender email address, for example "Imora <noreply@example.com>". Use an address you are allowed to send emails from.'
              }
              value={c.notifications.smtp.from}
              onChange={(v) => set("notifications.smtp.from", v)}
            />
          </fieldset>
          <TestEmail draft={c} save={save} />
        </Group>
      );
    },
  },
  {
    key: "templates",
    paths: ["templates.email"],
    render: (c, set) => (
      <Group
        title="Email templates"
        description={`Custom templates for the emails. If a template is empty, the default email is used.${c.notifications.smtp.enabled ? "" : " Turn on email to edit them."}`}
      >
        <TemplateField
          label="Welcome email template"
          name="welcome"
          tags={["username", "password", "displayName", "baseUrl"]}
          value={c.templates.email.welcomeTemplate}
          disabled={!c.notifications.smtp.enabled}
          onChange={(v) => set("templates.email.welcomeTemplate", v)}
        />
        <TemplateField
          label="Invite album template"
          name="album-invite"
          tags={["senderName", "recipientName", "albumId", "albumName", "baseUrl"]}
          value={c.templates.email.albumInviteTemplate}
          disabled={!c.notifications.smtp.enabled}
          onChange={(v) => set("templates.email.albumInviteTemplate", v)}
        />
        <TemplateField
          label="Update album template"
          name="album-update"
          tags={["recipientName", "albumId", "albumName", "baseUrl"]}
          value={c.templates.email.albumUpdateTemplate}
          disabled={!c.notifications.smtp.enabled}
          onChange={(v) => set("templates.email.albumUpdateTemplate", v)}
        />
      </Group>
    ),
  },
  {
    key: "memories",
    paths: ["memories.types"],
    render: (c, set) => (
      <Group
        title="Kinds of memories"
        description="Which memories people see. Each person can turn off more in their own preferences."
      >
        <For each={MEMORY_TYPES}>
          {(type) => (
            <Toggle
              label={type.label}
              hint={type.description}
              checked={memoryTypeOn(c, type.key)}
              onChange={(v) => set("memories.types", { ...c.memories.types, [type.key]: v })}
            />
          )}
        </For>
      </Group>
    ),
  },
  {
    key: "trash",
    paths: ["trash"],
    render: (c, set) => (
      <Group title="Trash">
        <Toggle
          label="Keep deleted photos in the trash"
          hint="Turned off, apps delete photos for good right away."
          checked={c.trash.enabled}
          onChange={(v) => set("trash.enabled", v)}
        />
        <NumberField
          label="Days in the trash"
          hint="After this, trashed photos are deleted for good."
          min={0}
          value={c.trash.days}
          onChange={(v) => set("trash.days", v)}
        />
      </Group>
    ),
  },
  {
    key: "users",
    paths: ["user.deleteDelay"],
    render: (c, set) => (
      <Group title="Account deletion">
        <NumberField
          label="Days before a deleted account is removed"
          hint="Until then an administrator can restore it."
          min={1}
          value={c.user.deleteDelay}
          onChange={(v) => set("user.deleteDelay", v)}
        />
      </Group>
    ),
  },
];

export default function AdminSettings() {
  const params = useParams<{ section?: string }>();
  const navigate = useNavigate();
  const [config, setConfig] = createSignal<SystemConfig>();
  const [defaults, setDefaults] = createSignal<SystemConfig>();
  const [draft, setDraft] = createSignal<SystemConfig>();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();

  onSettled(() => {
    Promise.all([systemConfig.get(), systemConfig.defaults()]).then(
      ([current, fallback]) => {
        setConfig(current);
        setDraft(structuredClone(current));
        setDefaults(fallback);
      },
      (e) => setError(message(e)),
    );
  });

  // `/admin/settings` opens the first section, or the one gallery's `?isOpen=` names.
  createEffect(
    () => params.section,
    (section) => {
      if (!section) navigate(adminSettingsFor(new URLSearchParams(window.location.search)), { replace: true });
    },
  );

  const section = createMemo(() => SECTIONS.find((s) => s.key === params.section));
  const label = () => ADMIN_SETTINGS.find((item) => item.href.endsWith(`/${params.section}`))?.label ?? "Settings";
  const dirty = createMemo(() => {
    const s = section();
    const d = draft();
    const c = config();
    return !!(s && d && c && s.paths.some((path) => JSON.stringify(get(d, path)) !== JSON.stringify(get(c, path))));
  });

  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const set = (path: string, value: any) => {
    const next = structuredClone(draft()!);
    const keys = path.split(".");
    let target = next;
    for (const key of keys.slice(0, -1)) target = target[key];
    target[keys.at(-1)!] = value;
    setDraft(next);
  };

  const save = async () => {
    const d = draft();
    if (!d) return;
    setBusy(true);
    try {
      const saved = await systemConfig.save(d);
      setConfig(saved);
      setDraft(structuredClone(saved));
      revalidate([getFeatures.key, getServerConfig.key]);
      toast("Settings saved");
    } catch (e) {
      toast(message(e));
    } finally {
      setBusy(false);
    }
  };

  // one write, solid applies signal writes on the next flush so chained `set` calls would lose all but the last.
  const reset = () => {
    const s = section();
    const d = defaults();
    if (!s || !d) return;
    const next = structuredClone(draft()!);
    for (const path of s.paths) {
      const keys = path.split(".");
      let target = next;
      for (const key of keys.slice(0, -1)) target = target[key];
      target[keys.at(-1)!] = structuredClone(get(d, path));
    }
    setDraft(next);
  };

  return (
    <div class="mx-auto flex max-w-2xl flex-col gap-8">
      <Title>{`${label()} · System settings · Imora`}</Title>
      <div class="flex flex-col gap-4">
        <div>
          <h1 class="display px-1 text-4xl">System settings</h1>
          <p class="mt-2 px-1 text-[14px] muted">
            Changes apply to Imora right away. A Gallery server sharing this database picks them up when it restarts.
          </p>
        </div>
        <nav
          class="-mx-1 flex gap-1 overflow-x-auto px-1 pb-1 [scrollbar-width:none] lg:hidden"
          aria-label="Settings sections"
        >
          <For each={ADMIN_SETTINGS}>
            {(item) => (
              <a
                class="nav-link shrink-0"
                href={item.href}
                data-current={item.href.endsWith(`/${params.section}`) || undefined}
              >
                {item.label}
              </a>
            )}
          </For>
        </nav>
      </div>

      <Show when={error()}>{(e) => <Alert message={e()} />}</Show>
      <Show
        when={draft()}
        fallback={
          <Show when={!error()}>
            <Spinner />
          </Show>
        }
      >
        {(d) => (
          <Show when={section()} fallback={<Alert message="This settings page does not exist." />}>
            {(s) => (
              <>
                {s().render(d(), set, save)}
                <div class="sticky bottom-4 flex justify-end gap-2">
                  <div class="surface flex gap-2 p-2 shadow-lg shadow-black/10 dark:shadow-black/50">
                    <button class="btn-quiet" onClick={reset} disabled={busy()}>
                      Reset to defaults
                    </button>
                    <button
                      class="btn-quiet"
                      onClick={() => setDraft(structuredClone(config()!))}
                      disabled={busy() || !dirty()}
                    >
                      Discard
                    </button>
                    <button class="btn-primary py-2" onClick={save} disabled={busy() || !dirty()}>
                      Save
                    </button>
                  </div>
                </div>
              </>
            )}
          </Show>
        )}
      </Show>
    </div>
  );
}
