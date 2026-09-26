import { createRouter } from "@solidjs/router";
import { lazy } from "solid-js";

import AuthenticatedLayout from "./components/AuthenticatedLayout";
import Index from "./pages/Index";
import NotFound from "./pages/NotFound";

export const Router = createRouter({
  routes: [
    { path: "/", component: Index },
    { path: "/auth/login", component: lazy(() => import("./pages/Login")) },
    { path: ["/share/:key", "/share/:key/photos/:assetId"], component: lazy(() => import("./pages/Share")) },
    { path: ["/s/:slug", "/s/:slug/photos/:assetId"], component: lazy(() => import("./pages/Share")) },
    {
      path: "/",
      component: AuthenticatedLayout,
      children: [
        { path: ["/photos", "/photos/:assetId"], component: lazy(() => import("./pages/Photos")) },
        { path: "/albums", component: lazy(() => import("./pages/Albums")) },
        { path: ["/albums/:id", "/albums/:id/photos/:assetId"], component: lazy(() => import("./pages/Album")) },
        { path: "/people", component: lazy(() => import("./pages/People")) },
        { path: ["/people/:id", "/people/:id/photos/:assetId"], component: lazy(() => import("./pages/Person")) },
        { path: ["/search", "/search/photos/:assetId"], component: lazy(() => import("./pages/Search")) },
        { path: "/explore", component: lazy(() => import("./pages/Explore")) },
        { path: "/places", component: lazy(() => import("./pages/Places")) },
        { path: "/shared-links", component: lazy(() => import("./pages/SharedLinks")) },
        { path: "/user-settings", component: lazy(() => import("./pages/UserSettings")) },
      ],
    },
    { path: "*404", component: NotFound },
  ],
});

export const { paths } = Router;
