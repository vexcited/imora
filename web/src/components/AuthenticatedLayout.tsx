import { useLocation, useNavigate } from "@solidjs/router";
import { createMemo, createSignal, Loading, onSettled, Show, type ParentProps } from "solid-js";
import IconLink from "~icons/tabler/link";
import IconLogout from "~icons/tabler/logout";
import IconMenu from "~icons/tabler/menu-2";
import IconSettings from "~icons/tabler/settings";
import IconShield from "~icons/tabler/shield-lock";
import IconUpload from "~icons/tabler/upload";

import type { User } from "../api";
import { getMe } from "../queries";
import { closeRealtime, openRealtime } from "../realtime";
import SearchPalette, { SearchTrigger, usePaletteShortcut } from "../search/SearchPalette";
import NotificationBell from "../notifications/Bell";
import DropZone from "../upload/DropZone";
import UploadPanel from "../upload/UploadPanel";
import { pickFiles, uploadFiles } from "../upload/uploads";
import Avatar from "./Avatar";
import Logo from "./Logo";
import { RestartOverlay, VersionAnnouncement } from "./Realtime";
import Sidebar from "./Sidebar";
import Spinner from "./Spinner";

function RedirectToLogin() {
  const navigate = useNavigate();
  // gallery's `continue`, so signing in comes back to the page asked for.
  const here = window.location.pathname + window.location.search;
  navigate(here === "/" ? "/auth/login" : `/auth/login?continue=${encodeURIComponent(here)}`, { replace: true });
  return null;
}

function AccountMenu(props: { user: User }) {
  return (
    <>
      <button
        class="account-trigger flex items-center gap-2 rounded-full p-0.5 pr-3 transition hover:bg-black/5 dark:hover:bg-white/8"
        popovertarget="account-menu"
        aria-label="Account"
      >
        <Avatar user={props.user} size={30} />
        <span class="hidden text-[13px] font-medium sm:inline">{props.user.name}</span>
      </button>

      <div
        id="account-menu"
        popover="auto"
        class="surface w-72 border border-hairline p-2 text-ink shadow-xl shadow-black/10 dark:(border-hairline-dark text-snow shadow-black/60)"
      >
        <div class="flex items-center gap-3 px-3 py-3">
          <Avatar user={props.user} size={40} />
          <div class="min-w-0">
            <p class="truncate font-semibold">{props.user.name}</p>
            <p class="truncate text-[13px] muted">{props.user.email}</p>
          </div>
        </div>
        <div class="my-1 h-px bg-hairline dark:bg-hairline-dark" />
        <a
          class="flex items-center gap-3 rounded-xl px-3 py-2.5 text-sm transition hover:bg-well dark:hover:bg-panel-raised"
          href="/shared-links"
          onClick={() => document.getElementById("account-menu")?.hidePopover()}
        >
          <IconLink class="size-4.5 muted" />
          Shared links
        </a>
        <a
          class="flex items-center gap-3 rounded-xl px-3 py-2.5 text-sm transition hover:bg-well dark:hover:bg-panel-raised"
          href="/user-settings"
          onClick={() => document.getElementById("account-menu")?.hidePopover()}
        >
          <IconSettings class="size-4.5 muted" />
          Settings
        </a>
        <Show when={props.user.isAdmin}>
          <a
            class="flex items-center gap-3 rounded-xl px-3 py-2.5 text-sm transition hover:bg-well dark:hover:bg-panel-raised"
            href="/admin/users"
            onClick={() => document.getElementById("account-menu")?.hidePopover()}
          >
            <IconShield class="size-4.5 muted" />
            Administration
          </a>
        </Show>
        <a
          class="flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-left text-sm text-danger transition hover:bg-danger/8 dark:(text-danger-dark hover:bg-danger-dark/10)"
          href="/auth/logout"
        >
          <IconLogout class="size-4.5" />
          Sign out
        </a>
      </div>
    </>
  );
}

function Header(props: { user: User; onMenu: () => void }) {
  const [searching, setSearching] = createSignal(false);
  usePaletteShortcut(() => setSearching(true));

  return (
    <header class="sticky top-0 z-20 border-b border-hairline/70 bg-canvas/75 backdrop-blur-xl backdrop-saturate-150 dark:(border-white/10 bg-night/70)">
      <div class="flex h-14 items-center gap-2 px-3 sm:gap-4 sm:px-5">
        <button
          class="btn-quiet -ml-1 size-9 px-0 text-ink lg:hidden dark:text-snow"
          aria-label="Open navigation"
          onClick={props.onMenu}
        >
          <IconMenu class="size-5" />
        </button>
        <a class="flex shrink-0 items-center gap-2 text-[15px] font-semibold lg:w-56" href="/photos" aria-label="Imora">
          <Logo size={24} />
          <span class="hidden sm:inline">Imora</span>
        </a>
        <div class="flex min-w-0 flex-1 justify-center">
          <SearchTrigger onOpen={() => setSearching(true)} />
        </div>
        <SearchPalette open={searching()} onClose={() => setSearching(false)} />
        <button
          class="btn-quiet shrink-0 px-2.5 text-ink lg:px-3.5 dark:text-snow"
          aria-label="Upload"
          onClick={() => void pickFiles().then((files) => uploadFiles(files))}
        >
          <IconUpload class="size-5" />
          <span class="hidden lg:inline">Upload</span>
        </button>
        <NotificationBell />
        <AccountMenu user={props.user} />
      </div>
    </header>
  );
}

/** the realtime socket, open while someone is signed in. */
function Realtime() {
  onSettled(() => {
    openRealtime();
    return () => closeRealtime();
  });
  return null;
}

export default function AuthenticatedLayout(props: ParentProps) {
  const user = createMemo(() => getMe());
  const [menu, setMenu] = createSignal(false);
  const location = useLocation();
  // files dropped on an album page go into that album, like gallery.
  const albumId = () => location.pathname.match(/^\/albums\/([0-9a-f-]{36})/)?.[1];

  return (
    <Loading fallback={<Spinner fullscreen />}>
      <Show when={user()} fallback={<RedirectToLogin />}>
        {(user) => (
          <>
            <Realtime />
            <VersionAnnouncement user={user()} />
            <RestartOverlay />
            <a
              class="fixed left-3 top-3 z-50 -translate-y-20 rounded-full bg-grape px-4 py-2 text-sm font-medium text-white shadow-lg transition focus:translate-y-0"
              href="#main"
              onClick={(event) => {
                // the router would take the fragment as a navigation, focus the page itself.
                event.preventDefault();
                document.getElementById("main")?.focus();
              }}
            >
              Skip to content
            </a>
            <Header user={user()} onMenu={() => setMenu(true)} />
            <Sidebar user={user()} open={menu()} onClose={() => setMenu(false)} />
            <DropZone
              target={() =>
                location.pathname.startsWith("/locked") ? { visibility: "locked" } : { albumId: albumId() }
              }
            />
            <UploadPanel />
            <div class="lg:pl-64">
              <main id="main" tabindex="-1" class="mx-auto max-w-6xl px-4 py-10 outline-none sm:px-8">
                {props.children}
              </main>
            </div>
          </>
        )}
      </Show>
    </Loading>
  );
}
