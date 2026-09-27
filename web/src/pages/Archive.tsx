import LibraryPage from "../timeline/LibraryPage";

// gallery's archive page timeline, unarchived and trashed photos leave it.
export default function Archive() {
  return (
    <LibraryPage
      title="Archive"
      base="/archive"
      options={() => ({ visibility: "archive" })}
      leaves={(change) => change !== "archive"}
      heading={(total) => (
        <div class="px-3 pb-2 pt-6 sm:px-7">
          <h1 class="display text-3xl">Archive</h1>
          <p class="mt-1 text-[15px] muted">
            {total() === undefined
              ? "Photos you archived stay out of your timeline."
              : `${total()!.toLocaleString()} ${total() === 1 ? "item" : "items"}, kept out of your timeline.`}
          </p>
        </div>
      )}
    />
  );
}
