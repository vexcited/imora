// the app navigation: the library, then settings and, for admins, administration. which pages
// show follows the same `sidebarWeb` preferences gallery's sidebar reads.

import { useLocation } from "@solidjs/router";
import { dynamic, type JSX } from "@solidjs/web";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconArchive from "~icons/tabler/archive";
import IconLock from "~icons/tabler/lock";
import IconTrash from "~icons/tabler/trash";
import IconCards from "~icons/tabler/cards";
import IconChartBar from "~icons/tabler/chart-bar";
import IconChevronDown from "~icons/tabler/chevron-down";
import IconClockPlus from "~icons/tabler/clock-plus";
import IconCompass from "~icons/tabler/compass";
import IconHeart from "~icons/tabler/heart";
import IconAlbum from "~icons/tabler/library-photo";
import IconLink from "~icons/tabler/link";
import IconShare from "~icons/tabler/users-group";
import IconMap from "~icons/tabler/map-2";
import IconTools from "~icons/tabler/tool";
import IconPhoto from "~icons/tabler/photo";
import IconSettings from "~icons/tabler/settings";
import IconShield from "~icons/tabler/shield-lock";
import IconStack from "~icons/tabler/stack-2";
import IconFaceId from "~icons/tabler/face-id";
import IconTransfer from "~icons/tabler/transfer";
import IconTool from "~icons/tabler/tool";
import IconUserCog from "~icons/tabler/user-cog";
import IconUsers from "~icons/tabler/users";
import IconX from "~icons/tabler/x";

import type { User } from "../api";
import { albums, type Album } from "../albums/api";
import { getFeatures, getPreferences } from "../queries";
import { formatSize } from "../settings/api";
import Logo from "./Logo";
import { ServerStatus } from "./Realtime";

type Icon = (props: { class?: string }) => JSX.Element;
type Child = { href: string; label: string };
type Item = { href: string; label: string; icon: Icon; exact?: boolean; children?: () => Child[] };

export const USER_SETTINGS: Child[] = [
  { href: "/user-settings", label: "Account" },
  { href: "/user-settings/security", label: "Password and PIN" },
  { href: "/user-settings/devices", label: "Devices" },
  { href: "/user-settings/api-keys", label: "API keys" },
  { href: "/user-settings/notifications", label: "Notifications" },
  { href: "/user-settings/preferences", label: "Preferences" },
  { href: "/user-settings/sharing", label: "Sharing" },
];

export const ADMIN_SETTINGS: Child[] = [
  { href: "/admin/settings/authentication", label: "Authentication" },
  { href: "/admin/settings/jobs", label: "Jobs" },
  { href: "/admin/settings/server", label: "Server" },
  { href: "/admin/settings/storage-template", label: "Storage template" },
  { href: "/admin/settings/email", label: "Email" },
  { href: "/admin/settings/templates", label: "Email templates" },
  { href: "/admin/settings/machine-learning", label: "Machine learning" },
  { href: "/admin/settings/classification", label: "Auto-classification" },
  { href: "/admin/settings/image", label: "Images" },
  { href: "/admin/settings/video-transcoding", label: "Video transcoding" },
  { href: "/admin/settings/location", label: "Map and location" },
  { href: "/admin/settings/metadata", label: "Metadata" },
  { href: "/admin/settings/memories", label: "Memories" },
  { href: "/admin/settings/nightly-tasks", label: "Nightly tasks" },
  { href: "/admin/settings/integrity-checks", label: "Integrity checks" },
  { href: "/admin/settings/storage-usage", label: "Storage usage" },
  { href: "/admin/settings/logging", label: "Logging" },
  { href: "/admin/settings/theme", label: "Theme" },
  { href: "/admin/settings/version-check", label: "Version check" },
  { href: "/admin/settings/trash", label: "Trash" },
  { href: "/admin/settings/users", label: "Account deletion" },
];

const OPEN_KEY = "imora.sidebar.open";

function readOpen(): Record<string, boolean> {
  try {
    return JSON.parse(localStorage.getItem(OPEN_KEY) ?? "{}");
  } catch {
    return {};
  }
}

const [openGroups, setOpenGroups] = createSignal<Record<string, boolean>>(readOpen());

function toggle(href: string, open: boolean) {
  const next = { ...openGroups(), [href]: open };
  setOpenGroups(next);
  try {
    localStorage.setItem(OPEN_KEY, JSON.stringify(next));
  } catch {
    // private windows may refuse storage, the choice then lasts for the visit.
  }
}

function NavItem(props: { item: Item; onNavigate: () => void }) {
  const location = useLocation();
  const Icon = dynamic(() => props.item.icon);
  const matches = (href: string, exact?: boolean) =>
    exact ? location.pathname === href : location.pathname === href || location.pathname.startsWith(`${href}/`);
  const children = createMemo(() => props.item.children?.() ?? []);
  const childActive = () => children().some((child) => matches(child.href, child.href === props.item.href));
  const active = () =>
    matches(props.item.href, props.item.exact) &&
    !children().some((c) => c.href !== props.item.href && matches(c.href));
  const open = () => openGroups()[props.item.href] ?? childActive();

  return (
    <li>
      <div class="flex items-center">
        <a
          class="side-link flex-1"
          href={props.item.href}
          data-current={active() || undefined}
          aria-current={active() ? "page" : undefined}
          onClick={props.onNavigate}
        >
          <Icon class="size-5 shrink-0" />
          <span class="truncate">{props.item.label}</span>
        </a>
        <Show when={children().length}>
          <button
            class="grid size-8 shrink-0 place-items-center rounded-full muted transition hover:(bg-black/5 text-ink) dark:hover:(bg-white/8 text-snow)"
            aria-label={open() ? `Hide ${props.item.label}` : `Show ${props.item.label}`}
            aria-expanded={open() ? "true" : "false"}
            onClick={() => toggle(props.item.href, !open())}
          >
            <IconChevronDown class={["size-4 transition", open() ? "" : "-rotate-90"]} />
          </button>
        </Show>
      </div>
      <Show when={open() && children().length}>
        <ul class="mb-1 ml-[1.35rem] mt-0.5 border-l border-hairline pl-2 dark:border-hairline-dark">
          <For each={children()}>
            {(child) => {
              const selected = () =>
                matches(child.href, child.href === props.item.href || child.href === "/user-settings");
              return (
                <li>
                  <a
                    class="side-sublink"
                    href={child.href}
                    data-current={selected() || undefined}
                    aria-current={selected() ? "page" : undefined}
                    onClick={props.onNavigate}
                  >
                    <span class="truncate">{child.label}</span>
                  </a>
                </li>
              );
            }}
          </For>
        </ul>
      </Show>
    </li>
  );
}

function Group(props: { title?: string; items: Item[]; onNavigate: () => void }) {
  return (
    <div>
      <Show when={props.title}>
        <p class="px-3 pb-1 pt-5 text-[11px] font-semibold uppercase tracking-wider faint">{props.title}</p>
      </Show>
      <ul class="flex flex-col gap-0.5">
        <For each={props.items}>{(item) => <NavItem item={item} onNavigate={props.onNavigate} />}</For>
      </ul>
    </div>
  );
}

function Storage(props: { user: User }) {
  const used = () => props.user.quotaUsageInBytes ?? 0;
  const quota = () => props.user.quotaSizeInBytes;
  const share = () => (quota() ? Math.min(1, used() / quota()!) : 0);
  return (
    <div class="px-3">
      <p class="text-[13px] font-medium">Storage</p>
      <Show when={quota()} fallback={<p class="mt-0.5 text-[12px] muted">{formatSize(used())} used</p>}>
        <div class="mt-2 h-1.5 overflow-hidden rounded-full bg-well dark:bg-panel-raised">
          <div
            class={["h-full rounded-full", share() > 0.9 ? "bg-danger" : "bg-grape dark:bg-wisteria"]}
            style={{ width: `${Math.max(2, share() * 100)}%` }}
          />
        </div>
        <p class="mt-1.5 text-[12px] muted">
          {formatSize(used())} of {formatSize(quota()!)}
        </p>
      </Show>
    </div>
  );
}

export default function Sidebar(props: { user: User; open: boolean; onClose: () => void }) {
  const preferences = createMemo(() => getPreferences());
  const features = createMemo(() => getFeatures());
  const [recent, setRecent] = createSignal<Album[]>([]);

  onSettled(() => {
    albums
      .list()
      .then((list) =>
        setRecent([...list].sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt)).slice(0, 3)),
      )
      .catch(() => setRecent([]));
  });

  const primary = createMemo<Item[]>(() => {
    const p = preferences();
    const items: Item[] = [
      { href: "/photos", label: "Photos", icon: IconPhoto },
      {
        href: "/explore",
        label: "Explore",
        icon: IconCompass,
        children: () => [
          { href: "/people", label: "People" },
          { href: "/places", label: "Places" },
          { href: "/memories", label: "Memories" },
          { href: "/recently-added", label: "Recently added" },
        ],
      },
    ];
    if (features()?.map) items.push({ href: "/map", label: "Map", icon: IconMap });
    if (p.memories.enabled && p.memories.sidebarWeb)
      items.push({ href: "/memories", label: "Memories", icon: IconCards });
    if (p.people.enabled && p.people.sidebarWeb) items.push({ href: "/people", label: "People", icon: IconUsers });
    if (p.sharedLinks.enabled && p.sharedLinks.sidebarWeb)
      items.push({ href: "/shared-links", label: "Shared links", icon: IconLink });
    items.push({ href: "/sharing", label: "Sharing", icon: IconShare });
    return items;
  });

  const library = createMemo<Item[]>(() => {
    const items: Item[] = [
      { href: "/favorites", label: "Favorites", icon: IconHeart },
      {
        href: "/albums",
        label: "Albums",
        icon: IconAlbum,
        exact: false,
        children: () =>
          recent().map((album) => ({ href: `/albums/${album.id}`, label: album.albumName || "Untitled" })),
      },
    ];
    if (preferences().recentlyAdded.sidebarWeb)
      items.push({ href: "/recently-added", label: "Recently added", icon: IconClockPlus });
    items.push({ href: "/utilities", label: "Utilities", icon: IconTools });
    items.push({ href: "/archive", label: "Archive", icon: IconArchive });
    items.push({ href: "/locked", label: "Locked folder", icon: IconLock });
    if (features()?.trash) items.push({ href: "/trash", label: "Trash", icon: IconTrash });
    return items;
  });

  const account: Item[] = [
    { href: "/user-settings", label: "Settings", icon: IconSettings, children: () => USER_SETTINGS },
  ];
  const admin: Item[] = [
    { href: "/admin/users", label: "Users", icon: IconUserCog },
    { href: "/admin/queues", label: "Job queues", icon: IconStack },
    { href: "/admin/server-status", label: "Server stats", icon: IconChartBar },
    { href: "/admin/storage-migration", label: "Storage migration", icon: IconTransfer },
    { href: "/admin/face-cleanup", label: "Face cleanup", icon: IconFaceId },
    { href: "/admin/maintenance", label: "Maintenance", icon: IconTool },
    { href: "/admin/settings", label: "System settings", icon: IconShield, children: () => ADMIN_SETTINGS },
  ];

  const Body = () => (
    <nav class="flex min-h-0 flex-1 flex-col overflow-y-auto px-3 pb-4 pt-3" aria-label="Primary">
      <Group items={primary()} onNavigate={props.onClose} />
      <Group title="Library" items={library()} onNavigate={props.onClose} />
      <Group title="You" items={account} onNavigate={props.onClose} />
      <Show when={props.user.isAdmin}>
        <Group title="Administration" items={admin} onNavigate={props.onClose} />
      </Show>
      <div class="mt-auto flex flex-col gap-3 pt-6">
        <Storage user={props.user} />
        <ServerStatus user={props.user} />
      </div>
    </nav>
  );

  return (
    <>
      <aside class="fixed bottom-0 left-0 top-14 z-10 hidden w-64 flex-col border-r border-hairline/70 bg-canvas dark:(border-white/10 bg-night) lg:flex">
        <Body />
      </aside>
      <Show when={props.open}>
        <div class="fixed inset-0 z-50 lg:hidden" role="dialog" aria-modal="true" aria-label="Navigation">
          <div class="absolute inset-0 bg-black/40 backdrop-blur-sm" onClick={props.onClose} />
          <aside class="absolute bottom-0 left-0 top-0 flex w-72 max-w-[85vw] flex-col bg-canvas shadow-2xl dark:bg-panel">
            <div class="flex h-14 shrink-0 items-center justify-between border-b border-hairline/70 px-4 dark:border-white/10">
              <a class="flex items-center gap-2 text-[15px] font-semibold" href="/photos" onClick={props.onClose}>
                <Logo size={24} />
                Imora
              </a>
              <button class="btn-quiet size-9 px-0" aria-label="Close navigation" onClick={props.onClose}>
                <IconX class="size-5" />
              </button>
            </div>
            <Body />
          </aside>
        </div>
      </Show>
    </>
  );
}
