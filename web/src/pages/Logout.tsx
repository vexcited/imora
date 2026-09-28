// gallery's `/auth/logout`: signs out, then follows the server's redirect, which may be the
// identity provider's. `?continue=` comes back to that page after signing in again.

import { Title } from "@solidjs/meta";
import { onSettled } from "solid-js";

import { auth, continueUrl } from "../api";
import Spinner from "../components/Spinner";
import { closeRealtime } from "../realtime";
import { cancelUploads } from "../upload/uploads";

export default function Logout() {
  onSettled(() => {
    closeRealtime();
    cancelUploads();
    const next = new URLSearchParams(window.location.search).get("continue");
    const login = next ? `/auth/login?${new URLSearchParams({ continue: continueUrl(next) })}` : "/auth/login";
    auth.logout().then(
      ({ redirectUri }) => window.location.assign(redirectUri === "/auth/login" ? login : redirectUri),
      () => window.location.assign(login),
    );
  });

  return (
    <>
      <Title>Signing out · Imora</Title>
      <Spinner fullscreen />
    </>
  );
}
