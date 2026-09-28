import { createRouter } from "@solidjs/router";
import { lazy } from "solid-js";

import AuthenticatedLayout from "./components/AuthenticatedLayout";
import Index from "./pages/Index";
import NotFound from "./pages/NotFound";

export const Router = createRouter({
  routes: [
    { path: "/", component: Index },
    { path: "/auth/:page", component: lazy(() => import("./pages/Auth")) },
    { path: "/maintenance", component: lazy(() => import("./pages/Maintenance")) },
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
        { path: ["/map", "/map/photos/:assetId"], component: lazy(() => import("./pages/MapPage")) },
        { path: "/utilities", component: lazy(() => import("./pages/Utilities")) },
        { path: "/utilities/geolocation", component: lazy(() => import("./pages/Geolocation")) },
        {
          path: ["/utilities/duplicates", "/utilities/duplicates/photos/:assetId"],
          component: lazy(() => import("./pages/Duplicates")),
        },
        {
          path: ["/utilities/large-files", "/utilities/large-files/photos/:assetId"],
          component: lazy(() => import("./pages/LargeFiles")),
        },
        {
          path: ["/recently-added", "/recently-added/photos/:assetId"],
          component: lazy(() => import("./pages/RecentlyAdded")),
        },
        { path: "/memories", component: lazy(() => import("./pages/Memories")) },
        { path: ["/memories/:id", "/memories/:id/photos/:assetId"], component: lazy(() => import("./pages/Memory")) },
        { path: "/shared-links", component: lazy(() => import("./pages/SharedLinks")) },
        { path: ["/user-settings", "/user-settings/:section"], component: lazy(() => import("./pages/UserSettings")) },
        { path: ["/favorites", "/favorites/photos/:assetId"], component: lazy(() => import("./pages/Favorites")) },
        { path: ["/archive", "/archive/photos/:assetId"], component: lazy(() => import("./pages/Archive")) },
        { path: ["/locked", "/locked/photos/:assetId"], component: lazy(() => import("./pages/Locked")) },
        { path: ["/trash", "/trash/photos/:assetId"], component: lazy(() => import("./pages/Trash")) },
        { path: "/admin/users", component: lazy(() => import("./pages/AdminUsers")) },
        { path: "/admin/users/:id", component: lazy(() => import("./pages/AdminUser")) },
        { path: "/admin/queues", component: lazy(() => import("./pages/AdminQueues")) },
        { path: "/admin/queues/:name", component: lazy(() => import("./pages/AdminQueue")) },
        { path: "/admin/server-status", component: lazy(() => import("./pages/AdminServerStats")) },
        { path: "/admin/storage-migration", component: lazy(() => import("./pages/AdminStorageMigration")) },
        {
          path: ["/admin/maintenance", "/admin/maintenance/integrity-report/:type"],
          component: lazy(() => import("./pages/AdminMaintenanceRoutes")),
        },
        { path: "/admin/face-cleanup", component: lazy(() => import("./pages/AdminFaceCleanup")) },
        { path: "/admin/face-cleanup/people", component: lazy(() => import("./pages/AdminFacePeople")) },
        { path: "/admin/face-cleanup/resolutions", component: lazy(() => import("./pages/AdminFaceResolutions")) },
        { path: "/admin/face-cleanup/people/:personId", component: lazy(() => import("./pages/AdminFaceReview")) },
        { path: "/admin/face-cleanup/:personId", component: lazy(() => import("./pages/AdminFaceReview")) },
        {
          path: ["/admin/settings", "/admin/settings/:section"],
          component: lazy(() => import("./pages/AdminSettings")),
        },
      ],
    },
    { path: "*404", component: NotFound },
  ],
});

export const { paths } = Router;
