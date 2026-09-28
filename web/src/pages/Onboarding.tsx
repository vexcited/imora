// `/auth/onboarding?step=`: gallery's first run steps. an admin on a server not set up yet also
// gets the server steps. the language and user privacy steps are left out: imora has no
// translations, and the privacy step only holds google cast, which imora does not have.

import { Title } from "@solidjs/meta";
import { revalidate, useNavigate, useSearchParams } from "@solidjs/router";
import type { JSX } from "@solidjs/web";
import { createEffect, createMemo, createSignal, onCleanup, onSettled, For, Loading, Show } from "solid-js";
import IconArrowLeft from "~icons/tabler/arrow-left";
import IconArrowRight from "~icons/tabler/arrow-right";
import IconBrandGithub from "~icons/tabler/brand-github";
import IconBrandPlay from "~icons/tabler/brand-google-play";
import IconBrandApple from "~icons/tabler/brand-apple";
import IconCloudCheck from "~icons/tabler/cloud-check";
import IconMobile from "~icons/tabler/device-mobile-down";
import IconMoon from "~icons/tabler/moon";
import IconServer from "~icons/tabler/server";
import IconSpy from "~icons/tabler/spy";
import IconSun from "~icons/tabler/sun";
import IconSunMoon from "~icons/tabler/sun-moon";

import { type SystemConfig, systemConfig } from "../admin/api";
import StorageTemplate, { type StorageTemplateValue, templateOptions } from "../admin/StorageTemplate";
import { onboarding, type User } from "../api";
import Dialog from "../components/Dialog";
import Logo from "../components/Logo";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import Toggle from "../components/Toggle";
import { getMe, getServerConfig } from "../queries";
import { isDark, setThemePreference } from "../theme";

type Step = {
  name: string;
  server: boolean;
  title?: string;
  icon?: (props: { class?: string }) => JSX.Element;
};

const STEPS: Step[] = [
  { name: "hello", server: false },
  { name: "theme", server: false, title: "Theme", icon: IconSunMoon },
  { name: "server_privacy", server: true, title: "Server Privacy", icon: IconSpy },
  { name: "storage_template", server: true, title: "Storage Template", icon: IconServer },
  { name: "backup", server: true, title: "Backups", icon: IconCloudCheck },
  { name: "mobile_app", server: false, title: "Mobile App", icon: IconMobile },
];

export default function Onboarding() {
  return (
    <Loading fallback={<Spinner fullscreen />}>
      <Flow />
    </Loading>
  );
}

function Flow() {
  const navigate = useNavigate();
  const [search] = useSearchParams();
  const me = createMemo(() => getMe());
  const config = createMemo(() => getServerConfig());

  createEffect(
    () => !!me(),
    (signedIn) => {
      if (!signedIn) navigate("/auth/login?continue=%2Fauth%2Fonboarding", { replace: true });
    },
  );

  // an admin of a server not set up yet also walks the server steps. the flag only changes once
  // the flow finishes, so the steps stay put while it runs.
  const server = createMemo(() => !!me()?.isAdmin && !config().isOnboarded);
  const steps = createMemo(() => STEPS.filter((step) => !step.server || server()));
  const index = createMemo(() =>
    Math.max(
      0,
      steps().findIndex((step) => step.name === search.step),
    ),
  );
  const step = () => steps()[index()];
  const previous = () => steps()[index() - 1];
  const next = () => steps()[index() + 1];

  const [busy, setBusy] = createSignal(false);
  // the admin steps edit a copy of the config, saved when their step is left.
  const [pendingSave, setPendingSave] = createSignal<() => Promise<void>>();

  const leave = async () => {
    const save = pendingSave();
    setPendingSave(undefined);
    if (save) await save();
  };

  const go = async (target: Step | undefined) => {
    setBusy(true);
    try {
      await leave();
      if (target) {
        navigate(`/auth/onboarding?step=${target.name}`);
        return;
      }
      if (me()?.isAdmin) {
        await onboarding.finishServer();
        revalidate(getServerConfig.key);
      }
      await onboarding.finishUser();
      revalidate(getMe.key);
      navigate("/photos", { replace: true });
    } catch (error) {
      toast((error as Error).message);
    } finally {
      setBusy(false);
    }
  };

  // a plain promise, solid 2 signals apply their writes later so one set cannot be read back.
  let adminConfig: Promise<SystemConfig> | undefined;
  const loadAdmin = () => (adminConfig ??= systemConfig.get());
  // each step saves on top of what the previous one saved.
  const saveAdmin = async (change: (config: SystemConfig) => SystemConfig) => {
    const saved = await systemConfig.save(change(await loadAdmin()));
    adminConfig = Promise.resolve(saved);
  };

  return (
    <main class="flex min-h-dvh flex-col p-4">
      <Title>Onboarding · Imora</Title>
      <div class="h-2 overflow-hidden rounded-md bg-black/10 dark:bg-white/12">
        <div
          class="h-2 rounded-md bg-grape transition-all duration-200 ease-out dark:bg-wisteria"
          style={{ width: `${(index() / steps().length) * 100}%` }}
        />
      </div>
      <div class="m-auto flex w-[min(100%,800px)] place-content-center py-8">
        <section class="surface flex w-full flex-col gap-4 rounded-3xl p-6 sm:p-8">
          <Show when={step().title}>
            <div class="flex items-center gap-2 text-grape dark:text-wisteria">
              <Show when={step().icon} keyed>
                {(Icon) => <Icon class="size-7" />}
              </Show>
              <p class="text-xl font-medium">{step().title}</p>
            </div>
          </Show>

          <Show when={step().name === "hello"}>
            <Hello user={me()!} server={server()} />
          </Show>
          <Show when={step().name === "theme"}>
            <Theme />
          </Show>
          <Show when={step().name === "server_privacy"}>
            <ServerPrivacy load={loadAdmin} save={saveAdmin} onPending={(save) => setPendingSave(() => save)} />
          </Show>
          <Show when={step().name === "storage_template"}>
            <Loading fallback={<Spinner />}>
              <Template
                user={me()!}
                load={loadAdmin}
                save={saveAdmin}
                onPending={(save) => setPendingSave(() => save)}
              />
            </Loading>
          </Show>
          <Show when={step().name === "backup"}>
            <Backup />
          </Show>
          <Show when={step().name === "mobile_app"}>
            <MobileApp />
          </Show>

          <div class="flex pt-4">
            <Show when={previous()}>
              {(target) => (
                <button class="btn-secondary" disabled={busy()} onClick={() => go(target())}>
                  <IconArrowLeft class="size-4.5" />
                  {target().title}
                </button>
              )}
            </Show>
            <div class="flex-1" />
            <button class="btn-primary" disabled={busy()} onClick={() => go(next())}>
              {next()?.title ?? "Done"}
              <IconArrowRight class="size-4.5" />
            </button>
          </div>
        </section>
      </div>
    </main>
  );
}

function Hello(props: { user: User; server: boolean }) {
  return (
    <div>
      <Logo size={96} />
      <p class="mt-4 mb-6 text-5xl font-medium text-grape dark:text-wisteria">Welcome, {props.user.name}</p>
      <p class="pb-6 text-2xl font-light">
        {props.server ? "Let's get your instance set up with some common settings." : "Let's get you started!"}
      </p>
    </div>
  );
}

function Theme() {
  const choice = (dark: boolean) => (
    <button
      type="button"
      class={[
        "flex aspect-square w-1/2 flex-col items-center justify-around rounded-3xl shadow-sm transition-all hover:shadow-xl",
        dark ? "bg-[#1c1c1e] text-wisteria" : "bg-white text-grape",
        isDark() === dark ? "ring-3 ring-grape dark:ring-wisteria" : "ring-1 ring-black/10 dark:ring-white/12",
      ]}
      onClick={() => setThemePreference(dark ? "dark" : "light")}
    >
      {dark ? <IconMoon class="size-24" /> : <IconSun class="size-24" />}
      <p class="text-4xl font-semibold">{dark ? "Dark" : "Light"}</p>
    </button>
  );
  return (
    <div class="flex flex-col gap-4">
      <p>Choose a color theme for your instance. You can change this later in your settings.</p>
      <div class="flex gap-4">
        {choice(false)}
        {choice(true)}
      </div>
    </div>
  );
}

type Save = (change: (config: SystemConfig) => SystemConfig) => Promise<void>;

function ServerPrivacy(props: {
  load: () => Promise<SystemConfig>;
  save: Save;
  onPending: (save: () => Promise<void>) => void;
}) {
  const [draft, setDraft] = createSignal<{ map: boolean; versionCheck: boolean }>();
  onSettled(() => {
    void props.load().then((config) => {
      setDraft({ map: config.map.enabled, versionCheck: config.newVersionCheck.enabled });
    });
  });
  const change = (patch: Partial<{ map: boolean; versionCheck: boolean }>) => {
    const next = { ...draft()!, ...patch };
    setDraft(next);
    props.onPending(async () => {
      await props.save((config) => ({
        ...config,
        map: { ...config.map, enabled: next.map },
        newVersionCheck: { ...config.newVersionCheck, enabled: next.versionCheck },
      }));
    });
  };
  return (
    <div class="flex flex-col gap-4">
      <p>The following (optional) features rely on external services, and can be disabled at any time in settings.</p>
      <Show when={draft()} fallback={<Spinner />}>
        {(value) => (
          <div>
            <Toggle
              label="Map"
              hint="The map feature relies on an external tile service (tiles.immich.cloud)"
              checked={value().map}
              onChange={(v) => change({ map: v })}
            />
            <Toggle
              label="Version Check"
              hint="The version check feature relies on periodic communication with version.opennoodle.de"
              checked={value().versionCheck}
              onChange={(v) => change({ versionCheck: v })}
            />
          </div>
        )}
      </Show>
    </div>
  );
}

function Template(props: {
  user: User;
  load: () => Promise<SystemConfig>;
  save: Save;
  onPending: (save: () => Promise<void>) => void;
}) {
  const options = createMemo(() => templateOptions());
  const [value, setValue] = createSignal<StorageTemplateValue>();
  onSettled(() => {
    void props.load().then((config) => setValue({ ...config.storageTemplate }));
  });
  const change = (next: StorageTemplateValue) => {
    setValue(next);
    props.onPending(async () => {
      await props.save((config) => ({ ...config, storageTemplate: next }));
    });
  };
  return (
    <div class="flex flex-col gap-2">
      <p>
        When enabled, this feature will auto-organize files based on a user-defined template. For more information,
        please see the{" "}
        <a
          class="text-grape underline dark:text-wisteria"
          href="https://docs.immich.app/administration/storage-template"
          target="_blank"
          rel="noreferrer"
        >
          documentation
        </a>
        .
      </p>
      <Show when={value()} fallback={<Spinner />}>
        {(current) => (
          <StorageTemplate
            minified
            value={current()}
            onChange={change}
            options={options()}
            label={props.user.storageLabel || props.user.id}
            userId={props.user.id}
          />
        )}
      </Show>
    </div>
  );
}

function Backup() {
  const parts = [
    "total copies of your data, including the original files. This includes 1 offsite copy and 2 local copies.",
    "local copies on different devices. This includes the main files and a backup of those files locally.",
    "offsite copy in the cloud or at another physical location.",
  ];
  return (
    <div class="flex flex-col gap-6">
      <div class="rounded-xl bg-black/4 p-5 leading-relaxed dark:bg-white/6">
        A{" "}
        <a
          class="text-grape underline dark:text-wisteria"
          href="https://www.backblaze.com/blog/the-3-2-1-backup-strategy/"
          target="_blank"
          rel="noreferrer"
        >
          3-2-1 backup strategy
        </a>{" "}
        is recommended to protect your data. You should keep copies of your uploaded photos/videos as well as the Imora
        database for a comprehensive backup solution.
      </div>
      <div>
        <h2 class="mb-6">A 3-2-1 backup includes:</h2>
        <div class="flex flex-col gap-6">
          <For each={parts}>
            {(text, index) => (
              <div class="flex items-start gap-6">
                <div class="flex size-12 shrink-0 items-center justify-center rounded-full bg-grape/90 text-xl font-semibold text-white">
                  {3 - index()}
                </div>
                <p class="pt-2 leading-relaxed">{text}</p>
              </div>
            )}
          </For>
        </div>
      </div>
      <p class="text-[13px] leading-relaxed muted">
        For more information about backing up, please refer to the{" "}
        <a
          class="text-grape underline dark:text-wisteria"
          href="https://docs.immich.app/administration/backup-and-restore/"
          target="_blank"
          rel="noreferrer"
        >
          documentation
        </a>
        .
      </p>
    </div>
  );
}

/** gallery's app download modal: the compatible mobile apps. */
function MobileApp() {
  const [open, setOpen] = createSignal(false);
  onCleanup(() => setOpen(false));
  const link = (href: string, label: string, icon: JSX.Element) => (
    <a class="btn-secondary w-full justify-start" href={href} target="_blank" rel="noreferrer">
      {icon}
      {label}
    </a>
  );
  return (
    <div class="flex flex-col gap-4">
      <p>Download the companion mobile app using the following options</p>
      <button class="btn-primary w-full" onClick={() => setOpen(true)}>
        <IconMobile class="size-4.5" />
        App Stores
      </button>
      <Dialog open={open()} title="App download links" onClose={() => setOpen(false)}>
        <div class="flex flex-col gap-3 py-2">
          {link(
            "https://github.com/open-noodle/gallery/releases",
            "Get it on GitHub",
            <IconBrandGithub class="size-4.5" />,
          )}
          {link(
            "https://play.google.com/store/apps/details?id=de.opennoodle.gallery",
            "Get it on Google Play",
            <IconBrandPlay class="size-4.5" />,
          )}
          {link(
            "https://apps.apple.com/us/app/noodle-gallery/id6761776289",
            "Download on the App Store",
            <IconBrandApple class="size-4.5" />,
          )}
        </div>
      </Dialog>
    </div>
  );
}
