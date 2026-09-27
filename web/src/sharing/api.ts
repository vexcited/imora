// shared links and downloads, which also work for visitors of a link.

import { api, type ServerConfig } from "../api";
import type { Album } from "../albums/api";

export type SharedAsset = {
  id: string;
  type: "IMAGE" | "VIDEO" | "AUDIO" | "OTHER";
  thumbhash: string | null;
  localDateTime: string;
  duration: string | number | null;
  livePhotoVideoId?: string | null;
  width: number | null;
  height: number | null;
  originalFileName?: string;
};

export type SharedLink = {
  id: string;
  description: string | null;
  password: string | null;
  userId: string;
  key: string;
  type: "ALBUM" | "INDIVIDUAL";
  createdAt: string;
  expiresAt: string | null;
  assets: SharedAsset[];
  album?: Album;
  allowUpload: boolean;
  allowDownload: boolean;
  showMetadata: boolean;
  slug: string | null;
};

export type LinkOptions = {
  description?: string | null;
  password?: string | null;
  slug?: string | null;
  expiresAt?: string | null;
  allowDownload?: boolean;
  allowUpload?: boolean;
  showMetadata?: boolean;
};

/** how a visitor authenticates: the link key or its custom slug. */
export type ShareAuth = { key: string } | { slug: string };

const params = (auth?: ShareAuth) => (auth ? `?${new URLSearchParams(auth)}` : "");

export const sharedLinks = {
  list: (albumId?: string) => api<SharedLink[]>("GET", `/shared-links${albumId ? `?albumId=${albumId}` : ""}`),
  createForAlbum: (albumId: string, options: LinkOptions) =>
    api<SharedLink>("POST", "/shared-links", { type: "ALBUM", albumId, ...options }),
  createForAssets: (assetIds: string[], options: LinkOptions) =>
    api<SharedLink>("POST", "/shared-links", { type: "INDIVIDUAL", assetIds, ...options }),
  update: (id: string, options: LinkOptions) => api<SharedLink>("PATCH", `/shared-links/${id}`, options),
  remove: (id: string) => api<void>("DELETE", `/shared-links/${id}`),
  me: (auth: ShareAuth) => api<SharedLink>("GET", `/shared-links/me${params(auth)}`),
  login: (auth: ShareAuth, password: string) =>
    api<SharedLink>("POST", `/shared-links/login${params(auth)}`, { password }),
};

/** the public address of a link, on the external domain when the server has one. */
export function linkUrl(link: SharedLink, config?: ServerConfig) {
  const base = (config?.externalDomain || location.origin).replace(/\/$/, "");
  return link.slug ? `${base}/s/${encodeURIComponent(link.slug)}` : `${base}/share/${link.key}`;
}

type DownloadInfo = { totalSize: number; archives: { size: number; assetIds: string[] }[] };

const stamp = () => {
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}_${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
};

/** posts a form so the browser downloads the archive itself, like gallery's web app. */
function postArchive(assetIds: string[], archiveName: string, auth?: ShareAuth) {
  const form = document.createElement("form");
  form.method = "post";
  form.action = `/api/download/archive${params(auth)}`;
  // the attachment response downloads in a hidden frame, the page and popup blockers stay out of it.
  const frame = document.createElement("iframe");
  frame.name = `download-${crypto.randomUUID()}`;
  frame.hidden = true;
  document.body.append(frame);
  setTimeout(() => frame.remove(), 10 * 60_000);
  form.target = frame.name;
  for (const [name, value] of Object.entries({ assetIds: assetIds.join(","), archiveName, edited: "true" })) {
    const input = document.createElement("input");
    input.type = "hidden";
    input.name = name;
    input.value = value;
    form.append(input);
  }
  document.body.append(form);
  form.submit();
  form.remove();
}

// the signed in user's archive size preference, remembered when preferences load.
let preferredArchiveSize: number | undefined;
export const rememberArchiveSize = (size: number) => (preferredArchiveSize = size);

/** downloads an album or a set of assets as one or more zip archives, returns their total size. */
export async function downloadArchive(
  name: string,
  target: { albumId: string } | { assetIds: string[] },
  auth?: ShareAuth,
) {
  const archiveSize = auth ? undefined : preferredArchiveSize;
  const info = await api<DownloadInfo>("POST", `/download/info${params(auth)}`, { ...target, archiveSize });
  const stem = name.replace(/[/\\?%*:|"<>]/g, "") || "imora";
  info.archives.forEach((archive, index) => {
    const suffix = info.archives.length > 1 ? `+${index + 1}` : "";
    // browsers drop form posts fired in the same task, so each archive gets its own tick.
    setTimeout(() => postArchive(archive.assetIds, `${stem}${suffix}-${stamp()}`, auth), index * 400);
  });
  return info;
}

/** the original of a single asset, as an attachment. */
export const originalUrl = (id: string, auth?: ShareAuth) =>
  `/api/assets/${id}/original?${new URLSearchParams({ ...auth, download: "true" })}`;

export function formatBytes(bytes: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value.toFixed(value >= 10 || unit === 0 ? 0 : 1)} ${units[unit]}`;
}
