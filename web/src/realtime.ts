// the realtime socket, gallery's `websocket` store: server events for the signed in user, shared
// with gallery since both servers sit in one socket.io cluster.

import { revalidate } from "@solidjs/router";
import { createSignal } from "solid-js";
import { io, type Socket } from "socket.io-client";

import { api, type ServerConfig } from "./api";
import { getFeatures, getServerConfig } from "./queries";
import type { Asset } from "./viewer/api";

export type ServerVersion = { major: number; minor: number; patch: number; prerelease: number | string | null };

export type ReleaseEvent = {
  isAvailable: boolean;
  checkedAt?: string;
  serverVersion: ServerVersion;
  releaseVersion: ServerVersion;
  type: "major" | "premajor" | "minor" | "preminor" | "patch" | "prepatch" | "prerelease" | null;
};

type RestartEvent = { isMaintenanceMode: boolean };

export type Events = {
  on_upload_success: (asset: Asset) => void;
  on_asset_update: (asset: Asset) => void;
  on_asset_trash: (ids: string[]) => void;
  on_asset_delete: (id: string) => void;
  on_asset_restore: (ids: string[]) => void;
  on_asset_hidden: (id: string) => void;
  on_asset_stack_update: () => void;
  on_album_update: (id: string) => void;
  on_person_thumbnail: (id: string) => void;
  on_user_delete: (id: string) => void;
  on_session_delete: (id: string) => void;
  on_config_update: () => void;
  on_new_release: (release: ReleaseEvent) => void;
  on_server_version: (version: ServerVersion) => void;
  on_notification: (notification: unknown) => void;
  AppRestartV1: (event: RestartEvent) => void;
  MaintenanceStatusV1: (status: import("./admin/api").MaintenanceStatus) => void;
  AssetEditReadyV2: (event: { asset: { id: string; thumbhash: string | null } }) => void;
};

const socket: Socket<Events> = io({
  path: "/api/socket.io",
  transports: ["websocket"],
  reconnection: true,
  forceNew: true,
  autoConnect: false,
});

export const [connected, setConnected] = createSignal(false);
export const [serverVersion, setServerVersion] = createSignal<ServerVersion>();
export const [release, setRelease] = createSignal<ReleaseEvent>();
export const [restarting, setRestarting] = createSignal<RestartEvent>();

/** listens to a server event, returns the unsubscribe function. */
export function on<E extends keyof Events>(event: E, handler: Events[E]) {
  socket.on(event, handler as never);
  return () => void socket.off(event, handler as never);
}

export const openRealtime = () => socket.connect();
export const closeRealtime = () => socket.disconnect();

/** `x.y.z` of a server version, gallery's `semverToName`. */
export const versionName = ({ major, minor, patch }: ServerVersion) => `v${major}.${minor}.${patch}`;

socket
  .on("connect", async () => {
    setConnected(true);
    // a restart is over once the server answers in the mode it announced.
    const state = restarting();
    if (state) {
      const { maintenanceMode } = await api<ServerConfig & { maintenanceMode: boolean }>("GET", "/server/config");
      if (maintenanceMode === state.isMaintenanceMode) location.reload();
    }
  })
  .on("disconnect", () => setConnected(false))
  .on("on_server_version", setServerVersion)
  .on("on_new_release", setRelease)
  .on("AppRestartV1", setRestarting)
  // the session is gone, as after signing out from another device.
  .on("on_session_delete", () => location.assign("/auth/logout"))
  .on("on_config_update", () => {
    revalidate(getServerConfig.key);
    revalidate(getFeatures.key);
  });

/**
 * gallery's timeline `WebsocketSupport`: changes are gathered and applied at most every 2.5
 * seconds, the first one right away.
 */
export function batched<T>(apply: (items: T[]) => void, wait = 2500) {
  let pending: T[] = [];
  let timer: ReturnType<typeof setTimeout> | undefined;
  let last = 0;
  const flush = () => {
    timer = undefined;
    last = Date.now();
    const items = pending;
    pending = [];
    if (items.length) apply(items);
  };
  return {
    push(...items: T[]) {
      pending.push(...items);
      const remaining = wait - (Date.now() - last);
      if (remaining <= 0 && !timer) flush();
      else timer ??= setTimeout(flush, Math.max(0, remaining));
    },
    cancel() {
      clearTimeout(timer);
      pending = [];
    },
  };
}
