import { query } from "@solidjs/router";

import { api, currentUser, sessions, type ServerConfig, type ServerFeatures } from "./api";

export const getServerConfig = query(() => api<ServerConfig>("GET", "/server/config"), "server-config");
export const getFeatures = query(() => api<ServerFeatures>("GET", "/server/features"), "server-features");
export const getMe = query(() => currentUser(), "me");
export const getSessions = query(() => sessions.list(), "sessions");
