import { Show } from "solid-js";

import LibraryPage from "../timeline/LibraryPage";

// gallery's recently added: the photos options without shared spaces, ordered and grouped by date added.
export default function RecentlyAdded() {
  return (
    <LibraryPage
      title="Recently added"
      base="/recently-added"
      stacking
      locating
      filterable
      byAdded
      options={(userId) => ({
        userId,
        visibility: "timeline",
        withStacked: true,
        withPartners: true,
        order: "desc",
        orderBy: "createdAt",
      })}
      heading={(total) => (
        <div class="px-3 pb-2 pt-6 sm:px-7">
          <h1 class="display text-3xl">Recently added</h1>
          <Show when={total() !== undefined}>
            <p class="mt-1 text-[15px] muted">
              {total()!.toLocaleString()} {total() === 1 ? "item" : "items"}
            </p>
          </Show>
        </div>
      )}
    />
  );
}
