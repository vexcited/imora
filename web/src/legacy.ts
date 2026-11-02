// gallery's urls that only redirect, and its `?isOpen=` settings links. the not found page resolves
// them, so the router's typed route list stays small enough for typescript.

import { ADMIN_SETTINGS } from "./components/Sidebar";

// gallery's accordion keys, `UserSettingsList.svelte` and `OpenQueryParam`, to imora's sections.
const USER_SECTIONS: Record<string, string> = {
  account: "",
  "user-usage-info": "",
  oauth: "",
  "api-keys": "api-keys",
  "authorized-devices": "devices",
  password: "security",
  "user-pin-code-settings": "security",
  notifications: "notifications",
  "app-settings": "preferences",
  "download-settings": "preferences",
  feature: "preferences",
  albums: "preferences",
  memories: "preferences",
  people: "preferences",
  "shared-links": "preferences",
  recentlyAdded: "preferences",
  sharing: "sharing",
};

// gallery's system settings accordions that imora has a section for.
const ADMIN_SECTIONS: Record<string, string> = {
  authentication: "authentication",
  oauth: "authentication",
  job: "jobs",
  server: "server",
  "storage-template": "storage-template",
  notifications: "email",
  memories: "memories",
  trash: "trash",
  "user-settings": "users",
  "machine-learning": "machine-learning",
  classification: "classification",
  image: "image",
  "video-transcoding": "video-transcoding",
  location: "location",
  metadata: "metadata",
  "nightly-tasks": "nightly-tasks",
  "integrity-checks": "integrity-checks",
  "storage-usage": "storage-usage",
  logging: "logging",
  theme: "theme",
  "version-check": "version-check",
};

const opened = (search: URLSearchParams) => search.get("isOpen")?.split(" ").filter(Boolean) ?? [];

/** the user settings page gallery's `?isOpen=` points at, or undefined without one. */
export function userSettingsFor(search: URLSearchParams) {
  const keys = opened(search);
  if (!keys.length) return undefined;
  const section = keys.map((key) => USER_SECTIONS[key]).find((found) => found !== undefined) ?? "";
  return section ? `/user-settings/${section}` : "/user-settings";
}

/** the system settings section gallery's `?isOpen=` points at, the first one otherwise. */
export function adminSettingsFor(search: URLSearchParams) {
  const section = opened(search)
    .map((key) => ADMIN_SECTIONS[key])
    .find(Boolean);
  return section ? `/admin/settings/${section}` : ADMIN_SETTINGS[0].href;
}

/** where one of gallery's redirect-only urls leads, undefined for a page that does not exist. */
export function legacyRedirect(pathname: string, search: URLSearchParams): string | undefined {
  const path = pathname.replace(/\/+$/, "") || "/";

  // the links of gallery's emails and apps, `/link?target=`.
  if (path === "/link") {
    const id = search.get("id");
    switch (search.get("target")) {
      case "unsubscribe":
        return "/user-settings/notifications";
      case "view_asset":
        if (id) return `/photos/${encodeURIComponent(id)}`;
        break;
    }
    return "/photos";
  }
  if (path === "/memory" || path.startsWith("/memory/")) return "/memories";
  if (path === "/sharing/sharedlinks") return "/shared-links";
  if (path === "/admin") return adminSettingsFor(search);
  if (path === "/admin/system-settings") return adminSettingsFor(search);
  if (path === "/admin/user-management") return "/admin/users";
  if (path === "/admin/jobs-status") return "/admin/queues";
  const photo = path.match(/^\/utilities\/geolocation\/photos\/([^/]+)$/);
  if (photo) return `/photos/${photo[1]}`;
  return undefined;
}
