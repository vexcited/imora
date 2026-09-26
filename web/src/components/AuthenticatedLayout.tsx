import { useNavigate } from "@solidjs/router";
import { createMemo, createSignal, Loading, Show, type ParentProps } from "solid-js";
import IconLogout from "~icons/tabler/logout";
import IconAlbum from "~icons/tabler/library-photo";
import IconLink from "~icons/tabler/link";
import IconPhoto from "~icons/tabler/photo";
import IconSettings from "~icons/tabler/settings";
import IconUsers from "~icons/tabler/users";

import { auth, type User } from "../api";
import { getMe } from "../queries";
import Avatar from "./Avatar";
import Logo from "./Logo";
import Spinner from "./Spinner";

function RedirectToLogin() {
  const navigate = useNavigate();
  navigate("/auth/login", { replace: true });
  return null;
}

function AccountMenu(props: { user: User }) {
  const [busy, setBusy] = createSignal(false);

  const logout = async () => {
    setBusy(true);
    try {
      const { redirectUri } = await auth.logout();
      // may point at the identity provider, so leave the app entirely.
      window.location.href = redirectUri;
    } catch {
      setBusy(false);
    }
  };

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
        <button
          class="flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-left text-sm text-danger transition hover:bg-danger/8 disabled:opacity-50 dark:(text-danger-dark hover:bg-danger-dark/10)"
          onClick={logout}
          disabled={busy()}
        >
          <IconLogout class="size-4.5" />
          Sign out
        </button>
      </div>
    </>
  );
}

function Header(props: { user: User }) {
  return (
    <header class="sticky top-0 z-10 border-b border-hairline/70 bg-canvas/75 backdrop-blur-xl backdrop-saturate-150 dark:(border-white/10 bg-night/70)">
      <div class="mx-auto flex h-14 max-w-6xl items-center gap-4 px-4 sm:px-6">
        <a class="flex items-center gap-2 text-[15px] font-semibold" href="/photos">
          <Logo size={24} />
          Imora
        </a>
        <nav class="flex flex-1 justify-center gap-1">
          <a class="nav-link" href="/photos">
            <IconPhoto class="size-4" />
            Photos
          </a>
          <a class="nav-link" href="/albums" aria-label="Albums">
            <IconAlbum class="size-4" />
            <span class="hidden sm:inline">Albums</span>
          </a>
          <a class="nav-link" href="/people" aria-label="People">
            <IconUsers class="size-4" />
            <span class="hidden sm:inline">People</span>
          </a>
        </nav>
        <AccountMenu user={props.user} />
      </div>
    </header>
  );
}

export default function AuthenticatedLayout(props: ParentProps) {
  const user = createMemo(() => getMe());

  return (
    <Loading fallback={<Spinner fullscreen />}>
      <Show when={user()} fallback={<RedirectToLogin />}>
        {(user) => (
          <>
            <Header user={user()} />
            <main class="mx-auto max-w-6xl px-4 py-10 sm:px-6">{props.children}</main>
          </>
        )}
      </Show>
    </Loading>
  );
}
