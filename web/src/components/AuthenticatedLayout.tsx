import { useNavigate } from "@solidjs/router";
import { createMemo, createSignal, Loading, Show, type ParentProps } from "solid-js";

import { auth, type User } from "../api";
import { getMe } from "../queries";
import Avatar from "./Avatar";

function RedirectToLogin() {
  const navigate = useNavigate();
  navigate("/auth/login", { replace: true });
  return null;
}

function Header(props: { user: User }) {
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
    <header class="topbar">
      <a class="brand" href="/photos">
        <img src="/favicon.svg" alt="" />
        Imora
      </a>
      <nav>
        <a href="/photos">Photos</a>
        <a href="/user-settings">Settings</a>
      </nav>
      <div class="account">
        <Avatar user={props.user} />
        <span class="account-name">{props.user.name}</span>
        <button class="button ghost" onClick={logout} disabled={busy()}>
          Sign out
        </button>
      </div>
    </header>
  );
}

export default function AuthenticatedLayout(props: ParentProps) {
  const user = createMemo(() => getMe());

  return (
    <Loading fallback={<div class="centered muted">Loading...</div>}>
      <Show when={user()} fallback={<RedirectToLogin />}>
        {(user) => (
          <>
            <Header user={user()} />
            <main class="content">{props.children}</main>
          </>
        )}
      </Show>
    </Loading>
  );
}
