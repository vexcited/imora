import { Title } from "@solidjs/meta";
import { revalidate, useNavigate, useParams } from "@solidjs/router";

import { adminSettingsFor } from "../legacy";
import type { JSX } from "@solidjs/web";
import { createEffect, createMemo, createSignal, createStore, For, Loading, onSettled, Show, snapshot } from "solid-js";
import IconSearch from "~icons/tabler/search";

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
import { get, Group, NumberField, type Section, Select, Text, TextList } from "../admin/fields";
import { MORE_SECTIONS } from "../admin/sections";

const message = (error: unknown) => (error instanceof ApiError ? error.message : "Something went wrong, try again.");
const GIB = 1024 ** 3;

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
  ["qualityAnalysis", "Quality analysis"],
  ["spatialScene", "Spatial Scene"],
];

const SECTIONS: Section[] = [
  {
    key: "authentication",
    paths: ["passwordLogin", "passkey", "oauth"],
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
        <Group title="Passkeys" description="Sign in with a passkey instead of a password.">
          <Toggle
            label="Sign in with a passkey"
            checked={c.passkey.enabled}
            onChange={(v) => set("passkey.enabled", v)}
          />
          <Text
            label="Passkey domain"
            hint="The domain passkeys belong to. Leave it empty to take it from each request. Changing it stops the passkeys made for the old one from working."
            value={c.passkey.domain ?? ""}
            placeholder="https://"
            onChange={(v) => set("passkey.domain", v || null)}
          />
          <TextList
            label="Additional domains"
            hint="Other trusted domains, as related origins. They only work while the passkey domain is reachable too."
            value={c.passkey.additionalDomains}
            placeholder="https://"
            add="Add domain"
            minimum={0}
            onChange={(v) => set("passkey.additionalDomains", v)}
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

const ALL_SECTIONS = [...SECTIONS, ...MORE_SECTIONS];

// what the search reads as one setting: a field or switch, a group of checkboxes, or a group's title.
const SETTING = "label:not(fieldset label), fieldset, h2";
const FLASH = ["rounded-lg", "outline-solid", "outline-2", "outline-offset-4", "outline-amethyst/60"];
const SHOWN = 4;

type Hit = { key: string; title: string; settings: { label: string; group: string; index: number }[] };

const words = (text: string | null | undefined) => (text ?? "").replace(/\s+/g, " ").trim();

/** the setting's own name, the first bit of text that is not wrapping other elements. */
const settingName = (element: Element) => {
  if (element.tagName === "H2") return words(element.textContent);
  const leaf = [...element.querySelectorAll("span, legend")].find((e) => !e.children.length && words(e.textContent));
  return words(leaf?.textContent ?? element.textContent);
};

/**
 * gallery's settings search also matches the settings inside each section. every section renders once into a
 * hidden copy when the search starts, so whatever a section shows is searchable without a keyword list.
 */
const searchSections = (root: HTMLElement, query: string): Hit[] => {
  const needle = query.trim().toLowerCase();
  const hits: Hit[] = [];
  for (const item of ADMIN_SETTINGS) {
    const key = item.href.split("/").pop()!;
    const container = root.querySelector(`[data-section="${key}"]`);
    const settings: Hit["settings"] = [];
    container?.querySelectorAll(SETTING).forEach((element, index) => {
      if (!words(element.textContent).toLowerCase().includes(needle)) return;
      const group = element.tagName === "H2" ? "" : words(element.closest("section")?.querySelector("h2")?.textContent);
      settings.push({ label: settingName(element), group, index });
    });
    if (settings.length || item.label.toLowerCase().includes(needle)) hits.push({ key, title: item.label, settings });
  }
  return hits;
};

export default function AdminSettings() {
  const params = useParams<{ section?: string }>();
  const navigate = useNavigate();
  const [config, setConfig] = createSignal<SystemConfig>();
  const [defaults, setDefaults] = createSignal<SystemConfig>();
  // the edited config, a store so a field's write reaches only what reads that field.
  const [draft, setDraft] = createStore<SystemConfig>({} as SystemConfig);
  const [loaded, setLoaded] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const [query, setQuery] = createSignal("");
  const [indexing, setIndexing] = createSignal(false);
  const [hits, setHits] = createSignal<Hit[]>([]);
  const [jump, setJump] = createSignal<{ key: string; index: number }>();
  let hidden: HTMLDivElement | undefined;
  let live: HTMLDivElement | undefined;

  onSettled(() => {
    Promise.all([systemConfig.get(), systemConfig.defaults()]).then(
      ([current, fallback]) => {
        setConfig(current);
        setDraft(() => structuredClone(current));
        setDefaults(fallback);
        setLoaded(true);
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

  const section = createMemo(() => ALL_SECTIONS.find((s) => s.key === params.section));
  const label = () => ADMIN_SETTINGS.find((item) => item.href.endsWith(`/${params.section}`))?.label ?? "Settings";
  const dirty = createMemo(() => {
    const s = section();
    const c = config();
    return !!(
      s &&
      loaded() &&
      c &&
      s.paths.some((path) => JSON.stringify(get(draft, path)) !== JSON.stringify(get(c, path)))
    );
  });

  // writes the one value at `path` into the draft.
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  const set = (path: string, value: any) =>
    setDraft((d) => {
      const keys = path.split(".");
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      let target: any = d;
      for (const key of keys.slice(0, -1)) target = target[key];
      target[keys.at(-1)!] = value;
    });

  const save = async () => {
    if (!loaded()) return;
    setBusy(true);
    try {
      const saved = await systemConfig.save(snapshot(draft));
      setConfig(saved);
      setDraft(() => structuredClone(saved));
      revalidate([getFeatures.key, getServerConfig.key]);
      toast("Settings saved");
    } catch (e) {
      toast(message(e));
    } finally {
      setBusy(false);
    }
  };

  // the hidden copy renders on the first search, a frame later its text can be read.
  createEffect(
    () => query().trim(),
    (text) => {
      if (!text) return void setHits([]);
      setIndexing(true);
      const run = () => {
        if (hidden && query().trim() === text) setHits(searchSections(hidden, text));
      };
      requestAnimationFrame(run);
      // again once the sections that wait on a request have rendered.
      setTimeout(run, 500);
    },
  );

  const open = (key: string, index?: number) => {
    setQuery("");
    if (index !== void 0) setJump({ key, index });
    navigate(`/admin/settings/${key}`);
  };

  // scrolls to the picked setting once its section is on screen, and outlines it for a moment.
  createEffect(
    () => [jump(), params.section, loaded()] as const,
    ([target, current, ready]) => {
      if (!target || target.key !== current || !ready) return;
      setJump(void 0);
      // the section may take a few frames to render, its storage template waits on a request.
      const find = (tries: number) => {
        const element = live?.isConnected ? live.querySelectorAll(SETTING)[target.index] : void 0;
        if (!element) return void (tries > 0 && requestAnimationFrame(() => find(tries - 1)));
        element.scrollIntoView({ block: "center", behavior: "smooth" });
        element.classList.add(...FLASH);
        setTimeout(() => element.classList.remove(...FLASH), 1600);
      };
      requestAnimationFrame(() => find(30));
    },
  );

  // the section's values back to the defaults.
  const reset = () => {
    const s = section();
    const fallback = defaults();
    if (!s || !fallback) return;
    for (const path of s.paths) set(path, structuredClone(get(fallback, path)));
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
        <label class="relative block">
          <IconSearch class="pointer-events-none absolute left-3.5 top-1/2 size-4.5 -translate-y-1/2 muted" />
          <input
            class="field rounded-full py-2 pl-10 text-sm"
            type="search"
            placeholder="Search settings"
            aria-label="Search settings"
            value={query()}
            onInput={(event) => setQuery(event.currentTarget.value)}
            onKeyDown={(event) => {
              const first = hits()[0];
              if (event.key !== "Enter" || !first) return;
              open(first.key, first.settings[0]?.index);
            }}
          />
        </label>
        <nav
          class="-mx-1 flex gap-1 overflow-x-auto px-1 pb-1 [scrollbar-width:none] lg:hidden"
          aria-label="Settings sections"
        >
          <For
            each={
              query().trim()
                ? ADMIN_SETTINGS.filter((item) => hits().some((hit) => item.href.endsWith(`/${hit.key}`)))
                : ADMIN_SETTINGS
            }
          >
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
        when={loaded()}
        fallback={
          <Show when={!error()}>
            <Spinner />
          </Show>
        }
      >
        <Show when={indexing()}>
          <div ref={hidden} hidden inert>
            <For each={ALL_SECTIONS}>
              {(s) => (
                <div data-section={s.key}>
                  <Loading fallback={null}>
                    {s.render(
                      draft,
                      () => void 0,
                      async () => void 0,
                    )}
                  </Loading>
                </div>
              )}
            </For>
          </div>
        </Show>
        <Show when={query().trim()}>
          <Show
            when={hits().length}
            fallback={<p class="px-1 py-8 text-center text-[15px] muted">No settings match this search.</p>}
          >
            <div class="list-card">
              <For each={hits()}>
                {(hit) => (
                  <div class="flex flex-col gap-1 px-5 py-3.5">
                    <button
                      class="w-fit cursor-pointer text-left font-medium hover:underline"
                      onClick={() => open(hit.key)}
                    >
                      {hit.title}
                    </button>
                    <For each={hit.settings.slice(0, SHOWN)}>
                      {(setting) => (
                        <button
                          class="w-fit cursor-pointer text-left text-[14px] text-grape hover:underline dark:text-wisteria"
                          onClick={() => open(hit.key, setting.index)}
                        >
                          {setting.group && setting.group !== setting.label ? `${setting.group} · ` : ""}
                          {setting.label}
                        </button>
                      )}
                    </For>
                    <Show when={hit.settings.length > SHOWN}>
                      <span class="text-[13px] muted">and {hit.settings.length - SHOWN} more</span>
                    </Show>
                  </div>
                )}
              </For>
            </div>
          </Show>
        </Show>
        {/* keyed: a section's fields are built once when it opens, then follow the draft field by field. */}
        <Show
          when={!query().trim() && section()}
          keyed
          fallback={
            <Show when={!query().trim()}>
              <Alert message="This settings page does not exist." />
            </Show>
          }
        >
          {(s) => (
            <>
              <div ref={live} class="contents">
                {s.render(draft, set, save)}
              </div>
              <div class="sticky bottom-4 flex justify-end gap-2">
                <div class="surface flex gap-2 p-2 shadow-lg shadow-black/10 dark:shadow-black/50">
                  <button class="btn-quiet" onClick={reset} disabled={busy()}>
                    Reset to defaults
                  </button>
                  <button
                    class="btn-quiet"
                    onClick={() => setDraft(() => structuredClone(config()!))}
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
      </Show>
    </div>
  );
}
